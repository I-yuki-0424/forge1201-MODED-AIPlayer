"""Efficiency unit E4 (TASK-20261206-093): every rewritten function of rl3 against the implementation it replaced (copied below as `old_*`), same inputs, bit-equal results."""
import unittest

import jax
import jax.numpy as jnp
import numpy as np

from rl3 import env as E, gen as G, obs as O, pitppo, pitsim as P, ppo, sim as S
from rl3.obs import RAY_DIRS, RAY_LEN
from rl3.sim import *          # noqa: F401,F403  (the names the old code uses)


# ------------------------------------------------------------------ the old movement simulator
def old_fall_from(w, x, y, z, col_air_at=None):
    """Land the bot falling from feet cell y in column x,z. Returns (landing y, dead, damage). `col_air_at`: a cell y treated as air (a block just broken)."""
    col = w[x + PAD, :, z + PAD]
    if col_air_at is not None:
        col = col.at[col_air_at + PAD].set(AIR)
    yp = jnp.arange(col.shape[0])
    below = yp < (y + PAD)
    blocking = below & (col != AIR) & (col != WATER)
    ymax = jnp.max(jnp.where(blocking, yp, -1))
    void = ymax < 0
    hit = col[jnp.clip(ymax, 0, col.shape[0] - 1)]
    lava = (~void) & (hit == LAVA)
    land = ymax + 1 - PAD
    dist = y - land
    wet = col[jnp.clip(ymax + 1, 0, col.shape[0] - 1)] == WATER
    dmg = jnp.where(wet, 0.0, jnp.maximum(0.0, dist - 3.0).astype(jnp.float32))
    dead = void | lava
    return jnp.where(dead, y, land), dead, dmg


def old_perturb(s):
    """The world hurts the bot once (recovery training): scaffolding near it collapses, or it is moved to another cell nearby.
    Returns (window, start, pos, hp, dead): only a 5 x 4 x 5 window of the world can change, so only that is written back."""
    k1, k2, k3 = jax.random.split(s.key, 3)
    kind = jax.random.randint(k1, (), 0, 2)
    x, y, z = s.pos[0], s.pos[1], s.pos[2]
    start = jnp.stack([x - 2 + PAD, y - 3 + PAD, z - 2 + PAD])
    win = jax.lax.dynamic_slice(s.w, start, (5, 4, 5))
    win_air = jnp.where(win == OWN, jnp.int8(AIR), win)
    w_col = jax.lax.dynamic_update_slice(s.w, win_air, start)
    ny, dead, dmg = old_fall_from(w_col, x, y, z)
    # displacement: the first standable of 48 random cells within 5 blocks, up to 5 below and 2 above
    ox = jax.random.randint(k2, (48,), -5, 6); oz = jax.random.randint(k3, (48,), -5, 6); oy = jax.random.randint(k3, (48,), -5, 3)
    cx = jnp.clip(x + ox, 0, NX - 1); cz = jnp.clip(z + oz, 0, NZ - 1); cy = jnp.clip(y + oy, 1, NY - 3)
    ok = jax.vmap(lambda a, b, c: standable(s.w, a, b, c))(cx, cy, cz)
    first = jnp.argmax(ok); found = jnp.any(ok)
    disp = jnp.where(found, jnp.stack([cx[first], cy[first], cz[first]]), s.pos)
    # a collapse that kills (an abyss) or drops the bot into water (the live planner swims it out) is not a movement failure the policy can recover from: it becomes a displacement
    collapsed = (kind == 0) & ~dead & (cell(w_col, x, ny, z) != WATER)
    dead = dead & collapsed
    pos = jnp.where(collapsed, jnp.stack([x, ny, z]), disp)
    window = jnp.where(collapsed, win_air, win)
    hp = s.hp - jnp.where(collapsed, dmg, 0.0)
    return window, start, pos, hp, jnp.where(collapsed, dead, False)


def old_bots_move(s, key):
    """Other bots wander: each tries a random walk step now and then (a moving obstacle)."""
    def one(b, k):
        k1, k2 = jax.random.split(k)
        d = jax.random.randint(k1, (), 0, 4)
        dxz = jnp.array(DIRS, jnp.int32)[d]
        nx, nz = b[0] + dxz[0], b[2] + dxz[1]
        fake = s._replace(pos=b)
        ok = standable(s.w, nx, b[1], nz) & (b[0] > -500) & (jax.random.uniform(k2) < 0.4)
        return jnp.where(ok, jnp.stack([nx, b[1], nz]), b)
    keys = jax.random.split(key, MAX_BOTS)
    return jax.vmap(one)(s.bots, keys)


def old_step(s, a, shaping=1.0, p_noise=1.0):
    """One decision. Returns (state, Out). An invalid action is a wait that costs 0.05."""
    k0, k1, k2, k3 = jax.random.split(s.key, 4)
    rs = all_results(s)
    pick = lambda x: x[a]
    r = jax.tree_util.tree_map(pick, rs)
    valid = r.valid
    u = jax.random.uniform(k1)
    fail_p = jnp.where(r.kind == 0, 1 - P_MOVE_OK, jnp.where(r.kind == 1, 1 - P_PLACE_OK, jnp.where(r.kind == 2, 1 - P_DIG_OK, 0.0)))
    ok = valid & (u >= fail_p * p_noise)
    d_old = dist3(s.pos, s.tgt)
    pos = jnp.where(ok, r.pos, s.pos)
    w = apply_edits(s.w, jnp.where(ok, r.edits, -1))
    pack = jnp.clip(s.pack + jnp.where(ok, r.dpack, 0), 0, PACK_CAP)
    hp = s.hp - jnp.where(ok, r.dmg, 0.0)
    dead = ok & r.dead
    near_other = jnp.any((jnp.abs(s.bots[:, 0] - pos[0]) <= 1) & (jnp.abs(s.bots[:, 2] - pos[2]) <= 1) & (s.bots[:, 0] > -500))
    on_other = cell(w, pos[0], pos[1] - 1, pos[2]) == OTHER
    bots = old_bots_move(s._replace(w=w), k2)
    s2 = s._replace(w=w, pos=pos, pack=pack, hp=hp, bots=bots, t=s.t + 1, last=jnp.where(valid, a, A_WAIT).astype(jnp.int32), key=k0)
    # the world hurts the bot once
    fire = (s2.pert_t == s2.t) & ~s2.perturbed
    window, start, ppos, php, dead_p = old_perturb(s2._replace(key=k3))
    old_win = jax.lax.dynamic_slice(s2.w, start, (5, 4, 5))
    s2 = s2._replace(w=jax.lax.dynamic_update_slice(s2.w, jnp.where(fire, window, old_win), start), pos=jnp.where(fire, ppos, s2.pos),
                     hp=jnp.where(fire, php, s2.hp), perturbed=s2.perturbed | fire)
    dead = dead | (fire & dead_p)
    dead = dead | (s2.hp <= 0)
    d_new = dist3(s2.pos, s2.tgt)
    improved = d_new < s2.best - 0.5
    since = jnp.where(improved, 0, s2.since + 1); best = jnp.where(improved, d_new, s2.best)
    visits = s2.visits.at[s2.pos[0], s2.pos[2]].add(1)
    arr = arrived(s2.pos, s2.tgt, s2.near, s2.near_y) & ~dead
    timeout = s2.t >= HORIZON
    done = arr | dead | timeout
    left = jnp.sum((s2.w == OWN).astype(jnp.float32))
    rew = -0.01 - jnp.where(valid, 0.0, 0.05) + shaping * 0.02 * (d_old - d_new)
    rew = rew - 0.2 * ((r.kind == 1) & ok & near_other).astype(jnp.float32) - 0.2 * on_other.astype(jnp.float32)
    rew = rew - 0.004 * jnp.minimum(s2.visits[s2.pos[0], s2.pos[2]].astype(jnp.float32), 12.0)       # going round the same cells again and again costs a little more each time
    rew = rew + jnp.where(arr, 1.0 - jnp.minimum(0.05 * left, 0.5), 0.0) + jnp.where(dead, -1.0, 0.0)
    s4 = s2._replace(since=since, best=best, visits=jnp.minimum(visits, 100))
    return s4, Out(rew, done, arr, dead, fire)


def old_rays_of(s):
    x, y, z = s.pos[0], s.pos[1], s.pos[2]
    out = []
    for dx, dz in RAY_DIRS:
        alive = jnp.asarray(True); run = jnp.float32(0)
        for k in range(1, RAY_LEN + 1):
            ok = S.standable(s.w, x + k * dx, y, z + k * dz)
            alive = alive & ok
            run = run + alive.astype(jnp.float32)
        out.append(run / RAY_LEN)
    return jnp.stack(out)


def old_step_batch(states, actions, bank, key, shaping, p_pert, p_noise=1.0):
    ns, out = jax.vmap(lambda s, a: old_step(s, a, shaping, p_noise))(states, actions)
    n = actions.shape[0]
    k1, k2 = jax.random.split(key)
    idx = jax.random.randint(k1, (n,), 0, bank['w'].shape[0])
    keys = jax.random.split(k2, n)
    fresh = jax.vmap(lambda i, k: E.reset_one(bank, i, k, p_pert))(idx, keys)
    d = out.done
    merged = jax.tree_util.tree_map(lambda a, b: jnp.where(d.reshape((-1,) + (1,) * (a.ndim - 1)), b, a), ns, fresh)
    return merged, out, states.scen, states.perturbed | out.perturbed_now


def old_evaluate_flags(policy, st, p_noise):
    def body(c, _):
        st, fin, arr, dead = c
        a = policy(st)
        ns, out = jax.vmap(lambda s, a: old_step(s, a, 0.0, p_noise))(st, a)
        ns = jax.tree_util.tree_map(lambda new, old: jnp.where(fin.reshape((-1,) + (1,) * (new.ndim - 1)), old, new), ns, st)
        arr = arr | (out.arrived & ~fin); dead = dead | (out.died & ~fin)
        return (ns, fin | out.done, arr, dead), None
    z = jnp.zeros(st.t.shape[0], bool)
    (st, fin, arr, dead), _ = jax.lax.scan(body, (st, z, z, z), None, length=S.HORIZON)
    return arr, dead, st.perturbed


# ------------------------------------------------------------------ the old pit simulator
def old_reach(f, ok, bot):
    """Walking distance (blocks) from the bot's column over the heightfield: step up 1, drop up to 3, on standable columns."""
    d = jnp.full((P.N, P.N), P.INF).at[bot[0], bot[1]].set(0.0)
    def body(_, d):
        best = d
        for dx, dz in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            nb = jnp.roll(d, (dx, dz), (0, 1))
            fn = jnp.roll(f, (dx, dz), (0, 1)); okn = jnp.roll(ok, (dx, dz), (0, 1))
            # wrap-around guards
            xs = jnp.arange(P.N)[:, None]; zs = jnp.arange(P.N)[None, :]
            inside = ((xs - dx >= 0) & (xs - dx < P.N) & (zs - dz >= 0) & (zs - dz < P.N))
            step = (f - fn <= 1) & (fn - f <= 3) & ok & okn & inside
            best = jnp.minimum(best, jnp.where(step, nb + 1.0, P.INF))
        return best
    return jax.lax.fori_loop(0, 40, body, d)


def old_dig_mask(m, x, z, f, depth):
    """Cells the arm digs from column (x, z) (feet level f): inside the sphere of reach, in the band or above (leftovers), not deeper than `depth` layers below the surface, never the block under the feet."""
    dy = P.YY - f - 1.0 - 0.12 + 0.0          # centre of the cell (y + 0.5) minus the eye (f + 1.62)
    d2 = (P.XX - x) ** 2 + (P.ZZ - z) ** 2 + dy ** 2
    floor = (P.XX == x) & (P.ZZ == z) & (P.YY == f - 1)
    return (d2 <= P.R2) & ((m == P.SOLID) | (m == P.WATER)) & (P.YY >= f - depth) & ~floor


def old_candidate_table(m, bot):
    """For every column and depth: dig count, water count, walking distance. Returns dict of [P.N, P.N, P.ND] arrays (+ f, ok, dist)."""
    f, ok = P.standable_cols(m)
    dist = old_reach(f, ok, bot)
    def one(x, z, depth):
        mk = old_dig_mask(m, x, z, f[x, z], depth)
        return jnp.sum(mk & (m == P.SOLID)), jnp.sum(mk & (m == P.WATER))
    xs, zs, ds = jnp.meshgrid(jnp.arange(P.N), jnp.arange(P.N), jnp.arange(1, P.ND + 1), indexing='ij')
    nd, nw = jax.vmap(jax.vmap(jax.vmap(one)))(xs, zs, ds)
    return dict(f=f, ok=ok, dist=dist, nd=nd, nw=nw)


def old_observe(s):
    """Returns (features [P.K, NF], mask [P.K], idx [P.K] flat candidate index (column * P.ND + depth - 1), glob [NG])."""
    m = s.m
    tb = old_candidate_table(m, s.bot)
    f, dist = tb['f'], tb['dist']
    nd = tb['nd'].astype(jnp.float32) + tb['nw'].astype(jnp.float32)
    valid = (tb['nd'] + tb['nw'] > 0) & (dist < P.INF / 2)[:, :, None] & tb['ok'][:, :, None]
    score = jnp.where(valid, nd - 0.35 * dist[:, :, None], -1e9)
    flat = score.reshape(-1)
    top_s, idx = jax.lax.top_k(flat, P.K)
    mask = top_s > -1e8
    x = idx // (P.N * P.ND); z = (idx // P.ND) % P.N; dd = idx % P.ND
    left = P.band_left(m).astype(jnp.float32)
    maxnd = jnp.maximum(1.0, jnp.max(nd))
    fb = f[s.bot[0], s.bot[1]]
    feats = []
    nd_k = nd.reshape(-1)[idx]
    nw_k = tb['nw'].reshape(-1)[idx].astype(jnp.float32)
    dist_k = dist[x, z]
    fk = f[x, z]
    # what the walk looks like after the dig: how many columns the bot could still walk to from the station (a bowl it cannot leave has very few), and what is left
    def after(xk, zk, ddk):
        mk = old_dig_mask(m, xk, zk, f[xk, zk], ddk + 1)
        m2 = jnp.where(mk, jnp.int8(P.AIR), m)
        f2, ok2 = P.standable_cols(m2)
        d2 = old_reach(f2, ok2, jnp.stack([xk, zk]))
        return jnp.sum((d2 < P.INF / 2) & ok2).astype(jnp.float32), P.band_left(m2).astype(jnp.float32)
    reach_after, left_after = jax.vmap(after)(x, z, dd)
    cols = jnp.stack([
        nd_k / 48.0, nw_k / 8.0, jnp.minimum(dist_k, 40.0) / 40.0, (fk - fb) / 3.0, nd_k / maxnd, dd.astype(jnp.float32),
        jnp.minimum(jnp.minimum(x, P.N - 1 - x), jnp.minimum(z, P.N - 1 - z)) / 8.0, left / 512.0 * jnp.ones(P.K), ((x == s.bot[0]) & (z == s.bot[1])).astype(jnp.float32),
        fk / 6.0, (x - 7.5) / 8.0, (z - 7.5) / 8.0, jnp.where(dd == 1, nd_k - tb['nd'].reshape(-1)[jnp.clip(idx - 1, 0, None)], 0.0) / 24.0, jnp.ones(P.K),
        reach_after / 256.0, (reach_after < 12.0).astype(jnp.float32), left_after / 512.0], axis=1)
    glob = jnp.stack([left / 512.0, s.t / P.MAX_STATIONS, jnp.sum(valid) / 512.0, fb / 6.0, (s.bot[0] - 7.5) / 8.0, (s.bot[1] - 7.5) / 8.0, s.last_n / 48.0, jnp.max(nd) / 48.0])
    return cols.astype(jnp.float32), mask, idx, glob.astype(jnp.float32)


def old_step_pit(s, a, idx):
    """Take candidate `a` (index into the P.K offered, `idx` their flat ids). Returns (state, POut)."""
    k0, k1 = jax.random.split(s.key)
    m = s.m
    flat = idx[a]
    x = flat // (P.N * P.ND); z = (flat // P.ND) % P.N; depth = flat % P.ND + 1
    f, ok = P.standable_cols(m)
    dist = old_reach(f, ok, s.bot)
    d = dist[x, z]
    mk = old_dig_mask(m, x, z, f[x, z], depth)
    n_solid = jnp.sum(mk & (m == P.SOLID)).astype(jnp.float32); n_water = jnp.sum(mk & (m == P.WATER)).astype(jnp.float32)
    m2 = jnp.where(mk, jnp.int8(P.AIR), m)
    moved = (x != s.bot[0]) | (z != s.bot[1])
    t_cost = P.T_DIG * n_solid + P.T_WATER * n_water + P.T_STATION + jnp.where(moved, P.T_WALK * d + P.T_MOVE, 0.0)
    # after digging: can the bot walk on? stuck = cells remain but no column with work is reachable from where it stands
    nb = jnp.stack([x, z])
    tb = old_candidate_table(m2, nb)
    work = (tb['nd'] + tb['nw'] > 0) & (tb['dist'] < P.INF / 2)[:, :, None] & tb['ok'][:, :, None]
    left = P.band_left(m2)
    stuck = (left > 0) & ~jnp.any(work)
    # the escape: pillar up (P.T_STUCK), the bot is put on the highest standable column with work (or anywhere)
    f2, ok2 = P.standable_cols(m2)
    nbot = jnp.where(stuck, jnp.stack([jnp.argmax(jnp.max(f2, axis=1)), jnp.argmax(jnp.max(f2, axis=0))]).astype(jnp.int32), nb.astype(jnp.int32))
    t_cost = t_cost + jnp.where(stuck, P.T_STUCK, 0.0)
    t = s.t + 1
    finished = left == 0
    # a bot that cannot reach any cell even after the escape (rock around them) ends the episode with leftovers
    done = finished | (t >= P.MAX_STATIONS)
    reward = -t_cost / 10.0 - jnp.where(done, P.T_LEFT * left.astype(jnp.float32) / 10.0, 0.0)
    ns = P.PState(m2, nbot, t, k0, n_solid + n_water)
    return ns, P.POut(reward, done, n_solid + n_water, moved.astype(jnp.float32), stuck.astype(jnp.float32), left.astype(jnp.float32))


# ------------------------------------------------------------------ comparisons
def same(test, a, b, what):
    la, ta = jax.tree_util.tree_flatten(a)
    lb, tb = jax.tree_util.tree_flatten(b)
    test.assertEqual(ta, tb, what)
    for i, (x, y) in enumerate(zip(la, lb)):
        x, y = np.asarray(x), np.asarray(y)
        test.assertEqual((x.shape, x.dtype), (y.shape, y.dtype), f'{what} leaf {i}')
        test.assertTrue(np.array_equal(x, y), f'{what} leaf {i}: {int((x != y).sum())} differ')


class MoveE4(unittest.TestCase):
    N_ENV = 40          # _few(40) = 4: the sparse paths and their fall-backs both run

    @classmethod
    def setUpClass(cls):
        cls.bank = jax.jit(G.make_bank)(jax.random.PRNGKey(0), E.scen_ids(35))
        cls.st = E.reset_all(cls.bank, jax.random.PRNGKey(1), cls.N_ENV, 1.0)
        cls.bank['w'] = cls.bank['w'].at[:, 8:20, 10:14, 8:20].set(jnp.where(cls.bank['w'][:, 8:20, 10:14, 8:20] == S.AIR, jnp.int8(S.OWN), cls.bank['w'][:, 8:20, 10:14, 8:20]))   # own blocks to count and collapse

    def test_e4_rays(self):
        same(self, jax.jit(jax.vmap(O.rays_of))(self.st), jax.jit(jax.vmap(old_rays_of))(self.st), 'rays')
        edge = self.st._replace(pos=jnp.tile(jnp.array([0, 1, S.NZ - 1], jnp.int32), (self.N_ENV, 1)))       # rays that leave the padded array
        same(self, jax.jit(jax.vmap(O.rays_of))(edge), jax.jit(jax.vmap(old_rays_of))(edge), 'rays at the edge')

    def test_e4_step_and_step_batch(self):
        new, old = jax.jit(E.step_batch), jax.jit(old_step_batch)
        mask = jax.jit(E.mask_batch)
        # fresh worlds with own blocks, perturbation in every episode, random valid actions: moves, digs, collapses, arrivals, deaths, resets
        st = E.reset_all(self.bank, jax.random.PRNGKey(2), self.N_ENV, 1.0)
        key = jax.random.PRNGKey(3)
        done = pert = arrived = 0
        for i in range(90):
            key, k1, k2 = jax.random.split(key, 3)
            a = jax.random.categorical(k1, jnp.where(mask(st), 0.0, -1e9))
            if i % 9 == 4:                    # many environments arrive and finish at once (the whole-batch fall-backs)
                st = st._replace(tgt=jnp.where((jnp.arange(self.N_ENV) % 2 == 0)[:, None], st.pos, st.tgt))
                a = jnp.where(jnp.arange(self.N_ENV) % 2 == 0, S.A_WAIT, a)
            x, y = new(st, a, self.bank, k2, 1.0, 1.0), old(st, a, self.bank, k2, 1.0, 1.0)
            same(self, x, y, f'step_batch {i}')
            st = x[0]
            done += int(x[1].done.sum()); pert += int(x[1].perturbed_now.sum()); arrived += int(x[1].arrived.sum())
        self.assertGreater(min(done, pert, arrived), 5, (done, pert, arrived))
        one = jax.tree_util.tree_map(lambda v: v[0], st)
        same(self, S.step(one, jnp.int32(S.A_PILLAR), 1.0, 1.0), old_step(one, jnp.int32(S.A_PILLAR), 1.0, 1.0), 'single step')

    def test_e4_draws_where_read(self):
        keys = jax.random.split(jax.random.PRNGKey(4), 12)
        every = jax.vmap(S.perturb_draws)(keys)
        for hits, k in ((2, 4), (9, 4)):
            m = jnp.arange(12) < hits
            got = E.draw_where(m, k, S.perturb_draws, keys)
            same(self, jax.tree_util.tree_map(lambda d: d[:hits], got), jax.tree_util.tree_map(lambda d: d[:hits], every), f'{hits} of 12')

    def test_e4_evaluate(self):
        st = E.reset_all(self.bank, jax.random.PRNGKey(5), self.N_ENV, 1.0)
        for seed in (6, 7):               # the second parameter set goes through the program compiled for the first
            params = ppo.init_params(jax.random.PRNGKey(seed), 32)
            pol = ppo.greedy_policy(params)
            same(self, ppo._run_greedy(params, st, 1.0), jax.jit(lambda s: old_evaluate_flags(pol, s, 1.0))(st), f'evaluate {seed}')


class PitE4(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        st = pitppo.reset_b(jax.random.PRNGKey(3), 12)
        # some chunks a few stations in, so that columns have different feet levels
        step = jax.jit(jax.vmap(P.step)); obs = jax.jit(jax.vmap(P.observe))
        for i in range(4):
            _, _, idx, _ = obs(st)
            st2, _ = step(st, jnp.arange(12) % 5, idx)
            st = jax.tree_util.tree_map(lambda a, b: jnp.where((jnp.arange(12) > 2 * i).reshape((-1,) + (1,) * (a.ndim - 1)), a, b), st2, st)
        cls.st = st

    def test_e4_reach_and_reachable(self):
        rng = np.random.default_rng(0)
        f = jnp.asarray(rng.integers(0, 4, (30, P.N, P.N)), jnp.int32)
        ok = jnp.asarray(rng.random((30, P.N, P.N)) < 0.7)
        # a serpentine longer than WALK_STEPS
        maze = np.zeros((P.N, P.N), bool); maze[::2] = True
        for i in range(1, P.N, 2): maze[i, (P.N - 1) if i % 4 == 1 else 0] = True
        f = f.at[0].set(0); ok = ok.at[0].set(jnp.asarray(maze))
        bot = jnp.asarray(rng.integers(0, P.N, (30, 2)), jnp.int32).at[0].set(0)
        d = jax.jit(jax.vmap(old_reach))(f, ok, bot)
        same(self, jax.jit(jax.vmap(P.reach))(f, ok, bot), d, 'reach')
        same(self, jax.jit(jax.vmap(P.reachable))(f, ok, bot), d < P.INF / 2, 'reachable')

    def test_e4_dig_mask_and_counts(self):
        rng = np.random.default_rng(1)
        m = jnp.asarray(rng.integers(0, 4, (P.N, P.N, P.H)), jnp.int8)
        n = 200
        x, z = jnp.asarray(rng.integers(0, P.N, (2, n)), jnp.int32)
        f = jnp.asarray(rng.integers(0, P.H + 1, n), jnp.int32); depth = jnp.asarray(rng.integers(1, P.ND + 1, n), jnp.int32)
        fn = lambda g: jax.jit(jax.vmap(lambda a, b, c, d: g(m, a, b, c, d)))(x, z, f, depth)
        same(self, fn(P.dig_mask), fn(old_dig_mask), 'dig_mask')
        for chunk in (m, self.st.m[7]):
            for bot in (jnp.array([0, 0]), jnp.array([9, 15])):
                same(self, jax.jit(P.candidate_table)(chunk, bot), jax.jit(old_candidate_table)(chunk, bot), 'candidate_table')

    def test_e4_observe_and_step(self):
        a = jax.jit(jax.vmap(P.observe))(self.st); b = jax.jit(jax.vmap(old_observe))(self.st)
        same(self, a, b, 'observe')
        for pick in (jnp.zeros(12, jnp.int32), jnp.arange(12) * 5):
            same(self, jax.jit(jax.vmap(P.step))(self.st, pick, a[2]), jax.jit(jax.vmap(old_step_pit))(self.st, pick, a[2]), 'step')

    def test_e4_episode_stats(self):
        pp = pitppo.init_params(jax.random.PRNGKey(6))
        pol = pitppo.net_policy(pp)
        a = pitppo.episode_stats(pol, jax.random.PRNGKey(9), 4, max_steps=6)
        b = pitppo.episode_stats(lambda *x: pol(*x), jax.random.PRNGKey(9), 4, max_steps=6)      # an unknown policy: compiled with the parameters as constants, as before
        for k in a:
            self.assertAlmostEqual(a[k], b[k], places=5, msg=k)


if __name__ == '__main__':
    unittest.main()
