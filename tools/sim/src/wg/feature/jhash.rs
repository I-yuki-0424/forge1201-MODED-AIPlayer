//! Unit W7: java.util.HashSet<BlockPos> as java.util.HashMap (JDK 21) keeps it, for its iteration order: the table (16, load factor 0.75,
//! doubled by resize with the lo/hi split), bins as lists until a ninth entry, then treeifyBin (a resize while the table is below 64, else a
//! red-black tree ordered by the spread hash as a signed int, whose `next` links, not the insertion order, are what an iterator follows:
//! putTreeVal links a new node after its tree parent, moveRootToFront puts the root first), TreeNode.split / untreeify on resize, and
//! removeNode / removeTreeNode (movable = false, as Iterator.remove calls it) with balanceDeletion. BlockPos is not Comparable for
//! comparableClassFor (Vec3i is), so equal hashes of distinct positions fall to tieBreakOrder's System.identityHashCode, which vanilla does
//! not repeat; positions with equal hashes lie 31 blocks apart in y and do not meet inside one feature.
use super::place::P;

const NIL: usize = usize::MAX;
#[derive(Clone, Debug)]
struct Node { h: i32, k: P, next: usize, prev: usize, parent: usize, left: usize, right: usize, red: bool, tree: bool }

#[derive(Clone, Debug, Default)]
pub struct JHashSet { tab: Vec<usize>, n: Vec<Node>, size: usize, thr: usize, free: Vec<usize> }

/// Vec3i.hashCode spread by HashMap.hash.
pub fn spread(p: &P) -> i32 {
    let k = (p.1.wrapping_add(p.2.wrapping_mul(31))).wrapping_mul(31).wrapping_add(p.0) as u32;
    (k ^ (k >> 16)) as i32
}
/// tieBreakOrder stand-in for equal hashes (vanilla: identity hash codes): Vec3i order.
fn tie(a: &P, b: &P) -> i32 { if (a.1, a.2, a.0) <= (b.1, b.2, b.0) { -1 } else { 1 } }

impl JHashSet {
    pub fn new() -> JHashSet { JHashSet::default() }
    pub fn len(&self) -> usize { self.size }
    pub fn is_empty(&self) -> bool { self.size == 0 }
    fn idx(&self, h: i32) -> usize { (h as u32 as usize) & (self.tab.len() - 1) }
    fn alloc(&mut self, h: i32, k: P, next: usize) -> usize {
        let nd = Node { h, k, next, prev: NIL, parent: NIL, left: NIL, right: NIL, red: false, tree: false };
        if let Some(i) = self.free.pop() { self.n[i] = nd; i } else { self.n.push(nd); self.n.len() - 1 }
    }
    pub fn contains(&self, k: P) -> bool {
        if self.tab.is_empty() { return false; }
        let h = spread(&k);
        let mut e = self.tab[self.idx(h)];
        while e != NIL { if self.n[e].h == h && self.n[e].k == k { return true; } e = self.n[e].next; }
        false
    }
    /// The iteration order.
    pub fn iter(&self) -> Vec<P> {
        let mut v = Vec::with_capacity(self.size);
        for &b in &self.tab { let mut e = b; while e != NIL { v.push(self.n[e].k); e = self.n[e].next; } }
        v
    }
    pub fn first(&self) -> Option<P> { self.tab.iter().find(|&&b| b != NIL).map(|&b| self.n[b].k) }
    /// add (putVal with onlyIfAbsent semantics for a set): true when new.
    pub fn add(&mut self, k: P) -> bool {
        if self.tab.is_empty() { self.resize(); }
        let h = spread(&k);
        let i = self.idx(h);
        let p = self.tab[i];
        if p == NIL { let x = self.alloc(h, k, NIL); self.tab[i] = x; }
        else if self.n[p].h == h && self.n[p].k == k { return false; }
        else if self.n[p].tree { if !self.put_tree_val(i, h, k) { return false; } }
        else {
            let mut p = p;
            let mut bin = 0;
            loop {
                let e = self.n[p].next;
                if e == NIL {
                    let x = self.alloc(h, k, NIL);
                    self.n[p].next = x;
                    if bin >= 7 { self.treeify_bin(h); }
                    break;
                }
                if self.n[e].h == h && self.n[e].k == k { return false; }
                p = e;
                bin += 1;
            }
        }
        self.size += 1;
        if self.size > self.thr { self.resize(); }
        true
    }
    fn resize(&mut self) {
        let old = self.tab.len();
        let (cap, thr) = if old > 0 { (old << 1, self.thr << 1) } else { (16, 12) };
        let old_tab = std::mem::replace(&mut self.tab, vec![NIL; cap]);
        self.thr = thr;
        for (j, &e) in old_tab.iter().enumerate() {
            if e == NIL { continue; }
            if self.n[e].next == NIL { let i = self.idx(self.n[e].h); self.tab[i] = e; }
            else if self.n[e].tree { self.split(e, j, old); }
            else {
                let (mut lh, mut lt, mut hh, mut ht) = (NIL, NIL, NIL, NIL);
                let mut x = e;
                while x != NIL {
                    let nx = self.n[x].next;
                    if (self.n[x].h as u32 as usize) & old == 0 { if lt == NIL { lh = x; } else { self.n[lt].next = x; } lt = x; }
                    else { if ht == NIL { hh = x; } else { self.n[ht].next = x; } ht = x; }
                    x = nx;
                }
                if lt != NIL { self.n[lt].next = NIL; self.tab[j] = lh; }
                if ht != NIL { self.n[ht].next = NIL; self.tab[j + old] = hh; }
            }
        }
    }
    fn treeify_bin(&mut self, h: i32) {
        if self.tab.len() < 64 { self.resize(); return; }
        let i = self.idx(h);
        let mut e = self.tab[i];
        let mut tl = NIL;
        while e != NIL {
            self.n[e].tree = true;
            self.n[e].prev = tl;
            tl = e;
            e = self.n[e].next;
        }
        let hd = self.tab[i];
        if hd != NIL { self.treeify(hd); }
    }
    /// TreeNode.treeify from the list headed by `hd` (its next order), then moveRootToFront.
    fn treeify(&mut self, hd: usize) {
        let mut root = NIL;
        let mut x = hd;
        while x != NIL {
            let next = self.n[x].next;
            self.n[x].left = NIL;
            self.n[x].right = NIL;
            if root == NIL { self.n[x].parent = NIL; self.n[x].red = false; root = x; }
            else {
                let (h, k) = (self.n[x].h, self.n[x].k);
                let mut p = root;
                loop {
                    let ph = self.n[p].h;
                    let dir = if ph > h { -1 } else if ph < h { 1 } else { tie(&k, &self.n[p].k) };
                    let xp = p;
                    p = if dir <= 0 { self.n[p].left } else { self.n[p].right };
                    if p == NIL {
                        self.n[x].parent = xp;
                        if dir <= 0 { self.n[xp].left = x; } else { self.n[xp].right = x; }
                        root = self.balance_insertion(root, x);
                        break;
                    }
                }
            }
            x = next;
        }
        self.move_root_to_front(root);
    }
    fn move_root_to_front(&mut self, root: usize) {
        if root == NIL || self.tab.is_empty() { return; }
        let i = self.idx(self.n[root].h);
        let first = self.tab[i];
        if root != first {
            self.tab[i] = root;
            let rp = self.n[root].prev;
            let rn = self.n[root].next;
            if rn != NIL { self.n[rn].prev = rp; }
            if rp != NIL { self.n[rp].next = rn; }
            if first != NIL { self.n[first].prev = root; }
            self.n[root].next = first;
            self.n[root].prev = NIL;
        }
    }
    fn root_of(&self, mut x: usize) -> usize { while self.n[x].parent != NIL { x = self.n[x].parent; } x }
    /// TreeNode.putTreeVal: false when present.
    fn put_tree_val(&mut self, i: usize, h: i32, k: P) -> bool {
        let first = self.tab[i];
        let root = self.root_of(first);
        let mut p = root;
        loop {
            let ph = self.n[p].h;
            let dir = if ph > h { -1 } else if ph < h { 1 } else if self.n[p].k == k { return false } else {
                // the searched subtrees (find) first: an equal key below either child
                if self.find(self.n[p].left, h, k) || self.find(self.n[p].right, h, k) { return false; }
                tie(&k, &self.n[p].k)
            };
            let xp = p;
            p = if dir <= 0 { self.n[p].left } else { self.n[p].right };
            if p == NIL {
                let xpn = self.n[xp].next;
                let x = self.alloc(h, k, xpn);
                self.n[x].tree = true;
                if dir <= 0 { self.n[xp].left = x; } else { self.n[xp].right = x; }
                self.n[xp].next = x;
                self.n[x].parent = xp;
                self.n[x].prev = xp;
                if xpn != NIL { self.n[xpn].prev = x; }
                let r = self.balance_insertion(root, x);
                self.move_root_to_front(r);
                return true;
            }
        }
    }
    fn find(&self, mut p: usize, h: i32, k: P) -> bool {
        while p != NIL {
            let ph = self.n[p].h;
            if ph > h { p = self.n[p].left; } else if ph < h { p = self.n[p].right; }
            else if self.n[p].k == k { return true; }
            else { return self.find(self.n[p].left, h, k) || self.find(self.n[p].right, h, k); }
        }
        false
    }
    fn rotate_left(&mut self, mut root: usize, p: usize) -> usize {
        if p == NIL { return root; }
        let r = self.n[p].right;
        if r == NIL { return root; }
        let rl = self.n[r].left;
        self.n[p].right = rl;
        if rl != NIL { self.n[rl].parent = p; }
        let pp = self.n[p].parent;
        self.n[r].parent = pp;
        if pp == NIL { root = r; self.n[r].red = false; }
        else if self.n[pp].left == p { self.n[pp].left = r; } else { self.n[pp].right = r; }
        self.n[r].left = p;
        self.n[p].parent = r;
        root
    }
    fn rotate_right(&mut self, mut root: usize, p: usize) -> usize {
        if p == NIL { return root; }
        let l = self.n[p].left;
        if l == NIL { return root; }
        let lr = self.n[l].right;
        self.n[p].left = lr;
        if lr != NIL { self.n[lr].parent = p; }
        let pp = self.n[p].parent;
        self.n[l].parent = pp;
        if pp == NIL { root = l; self.n[l].red = false; }
        else if self.n[pp].right == p { self.n[pp].right = l; } else { self.n[pp].left = l; }
        self.n[l].right = p;
        self.n[p].parent = l;
        root
    }
    fn red(&self, x: usize) -> bool { x != NIL && self.n[x].red }
    fn balance_insertion(&mut self, mut root: usize, mut x: usize) -> usize {
        self.n[x].red = true;
        loop {
            let mut xp = self.n[x].parent;
            if xp == NIL { self.n[x].red = false; return x; }
            if !self.n[xp].red { return root; }
            let mut xpp = self.n[xp].parent;
            if xpp == NIL { return root; }
            let xppl = self.n[xpp].left;
            if xp == xppl {
                let xppr = self.n[xpp].right;
                if self.red(xppr) { self.n[xppr].red = false; self.n[xp].red = false; self.n[xpp].red = true; x = xpp; }
                else {
                    if x == self.n[xp].right {
                        x = xp;
                        root = self.rotate_left(root, x);
                        xp = self.n[x].parent;
                        xpp = if xp == NIL { NIL } else { self.n[xp].parent };
                    }
                    if xp != NIL {
                        self.n[xp].red = false;
                        if xpp != NIL { self.n[xpp].red = true; root = self.rotate_right(root, xpp); }
                    }
                }
            } else if self.red(xppl) { self.n[xppl].red = false; self.n[xp].red = false; self.n[xpp].red = true; x = xpp; }
            else {
                if x == self.n[xp].left {
                    x = xp;
                    root = self.rotate_right(root, x);
                    xp = self.n[x].parent;
                    xpp = if xp == NIL { NIL } else { self.n[xp].parent };
                }
                if xp != NIL {
                    self.n[xp].red = false;
                    if xpp != NIL { self.n[xpp].red = true; root = self.rotate_left(root, xpp); }
                }
            }
        }
    }
    /// TreeNode.split on resize: lo and hi lists in next order, each untreeified at 6 or fewer, else treeified again when the other half
    /// is not empty (else the tree stays as it was).
    fn split(&mut self, b: usize, index: usize, bit: usize) {
        let (mut lh, mut lt, mut hh, mut ht, mut lc, mut hc) = (NIL, NIL, NIL, NIL, 0, 0);
        let mut e = b;
        while e != NIL {
            let next = self.n[e].next;
            self.n[e].next = NIL;
            if (self.n[e].h as u32 as usize) & bit == 0 { self.n[e].prev = lt; if lt == NIL { lh = e; } else { self.n[lt].next = e; } lt = e; lc += 1; }
            else { self.n[e].prev = ht; if ht == NIL { hh = e; } else { self.n[ht].next = e; } ht = e; hc += 1; }
            e = next;
        }
        if lh != NIL {
            if lc <= 6 { self.untreeify(lh); self.tab[index] = lh; } else { self.tab[index] = lh; if hh != NIL { self.treeify(lh); } }
        }
        if hh != NIL {
            if hc <= 6 { self.untreeify(hh); self.tab[index + bit] = hh; } else { self.tab[index + bit] = hh; if lh != NIL { self.treeify(hh); } }
        }
    }
    fn untreeify(&mut self, hd: usize) {
        let mut e = hd;
        while e != NIL { let nx = self.n[e].next; self.n[e] = Node { tree: false, prev: NIL, parent: NIL, left: NIL, right: NIL, red: false, ..self.n[e].clone() }; e = nx; }
    }
    /// iterator().next() then Iterator.remove(): removeNode(hash, key, null, false, movable = false).
    pub fn pop_first(&mut self) -> Option<P> {
        let i = self.tab.iter().position(|&b| b != NIL)?;
        let node = self.tab[i];
        let k = self.n[node].k;
        if self.n[node].tree { self.remove_tree_node(i, node); } else { self.tab[i] = self.n[node].next; }
        self.free.push(node);
        self.size -= 1;
        Some(k)
    }
    /// TreeNode.removeTreeNode(map, tab, movable = false).
    fn remove_tree_node(&mut self, index: usize, p: usize) {
        let first = self.tab[index];
        let mut root = first;
        let succ = self.n[p].next;
        let pred = self.n[p].prev;
        let first = if pred == NIL { self.tab[index] = succ; succ } else { self.n[pred].next = succ; first };
        if succ != NIL { self.n[succ].prev = pred; }
        if first == NIL { return; }
        if self.n[root].parent != NIL { root = self.root_of(root); }
        // movable is false: no untreeify here
        let (pl, pr) = (self.n[p].left, self.n[p].right);
        let replacement;
        if pl != NIL && pr != NIL {
            let mut s = pr;
            while self.n[s].left != NIL { s = self.n[s].left; }
            let c = self.n[s].red; self.n[s].red = self.n[p].red; self.n[p].red = c;
            let sr = self.n[s].right;
            let pp = self.n[p].parent;
            if s == pr { self.n[p].parent = s; self.n[s].right = p; }
            else {
                let sp = self.n[s].parent;
                self.n[p].parent = sp;
                if sp != NIL { if s == self.n[sp].left { self.n[sp].left = p; } else { self.n[sp].right = p; } }
                self.n[s].right = pr;
                if pr != NIL { self.n[pr].parent = s; }
            }
            self.n[p].left = NIL;
            self.n[p].right = sr;
            if sr != NIL { self.n[sr].parent = p; }
            self.n[s].left = pl;
            if pl != NIL { self.n[pl].parent = s; }
            self.n[s].parent = pp;
            if pp == NIL { root = s; } else if p == self.n[pp].left { self.n[pp].left = s; } else { self.n[pp].right = s; }
            replacement = if sr != NIL { sr } else { p };
        } else if pl != NIL { replacement = pl; } else if pr != NIL { replacement = pr; } else { replacement = p; }
        if replacement != p {
            let pp = self.n[p].parent;
            self.n[replacement].parent = pp;
            if pp == NIL { root = replacement; self.n[replacement].red = false; }
            else if p == self.n[pp].left { self.n[pp].left = replacement; } else { self.n[pp].right = replacement; }
            self.n[p].left = NIL; self.n[p].right = NIL; self.n[p].parent = NIL;
        }
        let r = if self.n[p].red { root } else { self.balance_deletion(root, replacement) };
        let _ = r;
        if replacement == p {
            let pp = self.n[p].parent;
            self.n[p].parent = NIL;
            if pp != NIL { if p == self.n[pp].left { self.n[pp].left = NIL; } else if p == self.n[pp].right { self.n[pp].right = NIL; } }
        }
    }
    fn balance_deletion(&mut self, mut root: usize, mut x: usize) -> usize {
        loop {
            if x == NIL || x == root { return root; }
            let mut xp = self.n[x].parent;
            if xp == NIL { self.n[x].red = false; return x; }
            if self.n[x].red { self.n[x].red = false; return root; }
            let mut xpl = self.n[xp].left;
            if xpl == x {
                let mut xpr = self.n[xp].right;
                if self.red(xpr) {
                    self.n[xpr].red = false; self.n[xp].red = true;
                    root = self.rotate_left(root, xp);
                    xp = self.n[x].parent;
                    xpr = if xp == NIL { NIL } else { self.n[xp].right };
                }
                if xpr == NIL { x = xp; }
                else {
                    let (sl, sr) = (self.n[xpr].left, self.n[xpr].right);
                    if !self.red(sr) && !self.red(sl) { self.n[xpr].red = true; x = xp; }
                    else {
                        if !self.red(sr) {
                            if sl != NIL { self.n[sl].red = false; }
                            self.n[xpr].red = true;
                            root = self.rotate_right(root, xpr);
                            xp = self.n[x].parent;
                            xpr = if xp == NIL { NIL } else { self.n[xp].right };
                        }
                        if xpr != NIL {
                            self.n[xpr].red = xp != NIL && self.n[xp].red;
                            let sr = self.n[xpr].right;
                            if sr != NIL { self.n[sr].red = false; }
                        }
                        if xp != NIL { self.n[xp].red = false; root = self.rotate_left(root, xp); }
                        x = root;
                    }
                }
            } else {
                if self.red(xpl) {
                    self.n[xpl].red = false; self.n[xp].red = true;
                    root = self.rotate_right(root, xp);
                    xp = self.n[x].parent;
                    xpl = if xp == NIL { NIL } else { self.n[xp].left };
                }
                if xpl == NIL { x = xp; }
                else {
                    let (sl, sr) = (self.n[xpl].left, self.n[xpl].right);
                    if !self.red(sl) && !self.red(sr) { self.n[xpl].red = true; x = xp; }
                    else {
                        if !self.red(sl) {
                            if sr != NIL { self.n[sr].red = false; }
                            self.n[xpl].red = true;
                            root = self.rotate_left(root, xpl);
                            xp = self.n[x].parent;
                            xpl = if xp == NIL { NIL } else { self.n[xp].left };
                        }
                        if xpl != NIL {
                            self.n[xpl].red = xp != NIL && self.n[xp].red;
                            let sl = self.n[xpl].left;
                            if sl != NIL { self.n[sl].red = false; }
                        }
                        if xp != NIL { self.n[xp].red = false; root = self.rotate_right(root, xp); }
                        x = root;
                    }
                }
            }
        }
    }
}
