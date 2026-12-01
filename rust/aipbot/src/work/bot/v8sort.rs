//! V8's `Array.prototype.sort` for arrays shorter than 64 (third_party/v8/builtins/array-sort.tq: one run found by `CountAndMakeRun`, then
//! `BinaryInsertionSort`), with the comparator called in the same order and the same number of times. Needed only where the JS sorts
//! with a comparator that is not a total order (`() => Math.random() - 0.5`, ties broken by a draw): there the result depends on the
//! algorithm and the draws it consumes. A consistent comparator gives the same result as Rust's stable sort, which callers use otherwise.

use std::cmp::Ordering;

/// Sorts `v` in place as V8 does (`cmp(a, b)` < 0: a first). Longer arrays than 63 fall back to a stable sort (V8 merges runs there;
/// no caller sorts that many with an inconsistent comparator).
pub fn sort<T>(v: &mut [T], mut cmp: impl FnMut(&T, &T) -> f64) {
    let n = v.len();
    if n < 2 {
        return;
    }
    if n >= 64 {
        v.sort_by(|a, b| {
            let c = cmp(a, b);
            if c < 0.0 {
                Ordering::Less
            } else if c > 0.0 {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        });
        return;
    }
    // CountAndMakeRun(0, n)
    let mut run = 2;
    let desc = cmp(&v[1], &v[0]) < 0.0;
    let mut idx = 2;
    while idx < n {
        let order = cmp(&v[idx], &v[idx - 1]);
        // (a NaN order breaks neither way, as in V8)
        if desc {
            if order >= 0.0 {
                break;
            }
        } else if order < 0.0 {
            break;
        }
        run += 1;
        idx += 1;
    }
    if desc {
        v[..run].reverse();
    }
    // BinaryInsertionSort(0, run, n)
    let mut start = run;
    while start < n {
        let (mut left, mut right) = (0usize, start);
        while left < right {
            let mid = left + ((right - left) >> 1);
            let order = cmp(&v[start], &v[mid]);
            if order < 0.0 {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        v[left..=start].rotate_right(1);
        start += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_like_a_stable_sort_for_a_total_order() {
        let mut a = vec![(3, 'a'), (1, 'b'), (3, 'c'), (2, 'd'), (1, 'e')];
        sort(&mut a, |x, y| f64::from(x.0 - y.0));
        assert_eq!(a, vec![(1, 'b'), (1, 'e'), (2, 'd'), (3, 'a'), (3, 'c')]);
        let mut d = vec![5, 4, 3, 2, 1, 0];
        sort(&mut d, |x, y| f64::from(*x - *y));
        assert_eq!(d, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn comparator_calls_follow_v8() {
        // [[1,0],[-1,0],[0,1],[0,-1]].sort(() => r() - 0.5) with r = 0.9, 0.1, 0.9, 0.1, 0.9: V8 calls cmp(v1, v0) first (the run), then
        // the binary insertion of index 2 and 3. Computed by hand from array-sort.tq.
        let draws = [0.9, 0.1, 0.9, 0.1, 0.9];
        let mut k = 0;
        let mut v = vec![[1, 0], [-1, 0], [0, 1], [0, -1]];
        sort(&mut v, |_, _| {
            let r = draws[k % draws.len()];
            k += 1;
            r - 0.5
        });
        // cmp(v1, v0) = +0.4: an ascending run; cmp(v2, v1) = -0.4 ends it at 2. Index 2: mid 1, +0.4 -> stays. Index 3: mid 1, -0.4 -> right 1;
        // mid 0, +0.4 -> left 1: inserted at 1.
        assert_eq!(v, vec![[1, 0], [0, -1], [-1, 0], [0, 1]]);
        assert_eq!(k, 5);
    }
}
