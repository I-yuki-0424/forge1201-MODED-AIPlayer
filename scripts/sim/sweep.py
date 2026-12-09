"""scripts/sim/sweep.py: the plan and the table of scripts/sim/sweep.sh (docs/proposed/sim-real/unit-sweep.md). Standard library only, run with python3 -I.

  expand TREE PLAN SWEEP_SEED X,Z CAP [force]   the plan -> one line per run: `name script seed x,z cap pin [NAME=value ...]` (pin any|vps|pc); `force` = CAP was given explicitly: it beats the CI plan's per-test cap
  report OUT                            OUT/lines/*/{status,host,log,out/sweep/*.json} -> the summary (stdout), last line SWEEP-OK|SWEEP-INCOMPLETE
"""
import glob, hashlib, json, math, os, re, statistics, sys

ARG = re.compile(r'^[A-Z][A-Z0-9_]{0,40}=[A-Za-z0-9._/,:-]{0,200}$')


def ci_plan(tree):
    """name -> (script relative to scripts/t26 without .js, cap) from the commit's scripts/ci/plan.txt"""
    out = {}
    try:
        for l in open(os.path.join(tree, 'scripts/ci/plan.txt')):
            f = l.split()
            if len(f) >= 4 and not l.lstrip().startswith('#') and f[3].isdigit():
                out[f[0]] = (f[1][:-3], int(f[3]))
    except OSError:
        pass
    return out


def resolve(tree, plan, test):
    """test -> (script for PROBE_TEST, default cap or None)"""
    if test.endswith('.js'):
        s = test[:-3]
    elif os.path.isfile(os.path.join(tree, 'scripts/t26', test + '.js')):
        s = test
    elif test in plan:
        s = plan[test][0]
    else:
        raise SystemExit(f'sweep: unknown test {test!r} (no scripts/t26/{test}.js, not in scripts/ci/plan.txt)')
    if not re.fullmatch(r'[A-Za-z0-9_./-]{1,57}', s) or not os.path.isfile(os.path.join(tree, 'scripts/t26', s + '.js')):
        raise SystemExit(f'sweep: no script scripts/t26/{s}.js')
    cap = plan[test][1] if test in plan else next((c for n, (sc, c) in plan.items() if sc == s), None)
    return s + '.js', cap


def drawn_seed(sweep_seed, test, i):
    return int.from_bytes(hashlib.sha256(f'{sweep_seed}:{test}:{i}'.encode()).digest()[:8], 'big', signed=True)


def expand(tree, planf, sweep_seed, xz0, cap0, force=False):
    plan, lines, names, drawn = ci_plan(tree), [], set(), {}
    for n, raw in enumerate(open(planf), 1):
        f = raw.split('#', 1)[0].split()
        if not f:
            continue
        pin = 'any'
        rest = []
        for a in f:
            if a in ('@vps', '@pc'):
                pin = a[1:]
            else:
                rest.append(a)
        f = rest
        bad = lambda why: SystemExit(f'sweep: plan line {n}: {why}: {raw.strip()}')
        if len(f) >= 2 and re.fullmatch(r'x[0-9]{1,4}', f[1]):
            test, count, args, runs = f[0], int(f[1][1:]), f[2:], []
            for _ in range(count):
                i = drawn.get(test, 0); drawn[test] = i + 1
                runs.append((f'{re.sub(r"[^A-Za-z0-9_-]", "_", test.split("/")[-1].removesuffix(".js"))}-s{i:03d}', drawn_seed(sweep_seed, test, i), xz0))
        elif len(f) >= 4:
            name, test, seed, xz, args = f[0], f[1], f[2], f[3], f[4:]
            if not re.fullmatch(r'-?[0-9]{1,20}', seed) or not re.fullmatch(r'-?[0-9]{1,8},-?[0-9]{1,8}|auto', xz):
                raise bad('bad seed or x,z')
            runs = [(name, int(seed), xz)]
        else:
            raise bad('expected `name test seed x,z [args]` or `test xN [args]`')
        script, cap = resolve(tree, plan, test)
        cap = cap0 if force else (cap or cap0)
        keep = []
        for a in args:
            if not ARG.fullmatch(a):
                raise bad(f'bad argument {a}')
            if a.startswith('CAP='):
                cap = int(a[4:])
            else:
                keep.append(a)
        for name, seed, xz in runs:
            if not re.fullmatch(r'[A-Za-z0-9_-]{1,40}', name) or name in names:
                raise bad(f'bad or repeated name {name}')
            names.add(name)
            lines.append(' '.join([name, script, str(seed), xz, str(cap), pin] + keep))
    if not lines:
        raise SystemExit('sweep: the plan has no lines')
    print('\n'.join(lines))


def wilson(k, n, z=1.96):
    if n == 0:
        return 0.0, 1.0
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return max(0.0, c - h), min(1.0, c + h)


def js(v):
    """a field that is sometimes a JSON string (said, jobEnd): parsed when it can be"""
    if isinstance(v, str):
        try:
            return json.loads(v)
        except ValueError:
            return v
    return v


def classes(det, deaths_of):
    """failure classes of one failed trial, the main one first"""
    out = []
    if not isinstance(det, dict):
        return ['no detail']
    d = det.get('deaths') or 0
    if d:
        out.append('died: ' + (deaths_of[-1] if deaths_of else '?') + (f' (x{d})' if d > 1 else ''))
    said = js(det.get('said'))
    if isinstance(said, dict) and said.get('ok') is False:
        sd = js(said.get('detail'))
        why = ''
        if isinstance(sd, dict):
            why = sd.get('why') or sd.get('phase') or ''
        elif isinstance(sd, str):   # cut by the test (700 characters): the why/phase field from the text
            m = re.search(r'"(?:why|phase)":"([^"]*)', sd) or re.search(r'"(step)":"([^"]*)', sd)
            why = (m.group(1) if m.lastindex == 1 else f'{m.group(1)} {m.group(2)}') if m else sd[:40]
        out.append(f"{said.get('reason') or 'failed'}" + (f': {re.sub(r"[0-9]+", "N", str(why))[:60]}' if why else ''))
    for st in det.get('steps') or []:
        if isinstance(st, dict) and st.get('ok') is False:
            out.append(f"step {st.get('item', '?')}: {st.get('reason') or ('timeout' if st.get('timeout') else 'failed')}")
            break
    state = det.get('state')
    if state and state not in ('finished', 'done', 'ok'):
        out.append(f'state {state}')
    if det.get('timeout') is True:
        out.append('timeout')
    if (det.get('tempScanLeft') or 0) > 0 or (det.get('registeredTempsLeft') or 0) > 0:
        out.append('dirty: temp blocks left')
    if (det.get('dirtyLayers') or 0) > 0:
        out.append('dirty layers')
    if det.get('gaps'):
        out.append('gaps')
    if isinstance(det.get('wrong'), (int, list)) and det.get('wrong'):
        out.append('wrong cells')
    if det.get('sky') is False:
        out.append('no sky at the end')
    if det.get('fell') is True:
        out.append('fell')
    je = js(det.get('jobEnd'))
    if isinstance(je, dict) and je.get('problems'):
        p = je['problems'][0]
        out.append('problem: ' + str(p.get('kind') or p.get('reason') or p if isinstance(p, dict) else p)[:60])
    if det.get('err'):
        out.append('error: ' + str(det['err'])[:60])
    return out or ['failed (no known field)']


DEATH = re.compile(r'\[sim\] death t\d+ day \d+ (\S+) (.+?) at -?\d+,-?\d+,-?\d+;')
DET = re.compile(r'\[det\] ([0-9a-f]{16}) \(ticks (\d+)')


def report(out):
    lines = [l.split() for l in open(os.path.join(out, 'lines.txt')) if l.strip()]
    sha = open(os.path.join(out, 'sha')).read().strip() if os.path.exists(os.path.join(out, 'sha')) else '?'
    pc_state = open(os.path.join(out, 'pc.state')).read().strip() if os.path.exists(os.path.join(out, 'pc.state')) else '?'
    wall = int(open(os.path.join(out, 'wall_s')).read()) if os.path.exists(os.path.join(out, 'wall_s')) else 0
    tests, rows, missing, hosts = {}, [], 0, {'vps': 0, 'pc': 0}
    for f in lines:
        name, script, seed, xz, cap, pin, args = f[0], f[1], f[2], f[3], f[4], f[5], f[6:]
        d = os.path.join(out, 'lines', name)
        st = {}
        try:
            st = dict(kv.split('=', 1) for kv in open(os.path.join(d, 'status')).read().split())
        except OSError:
            missing += 1
        host = open(os.path.join(d, 'host')).read().strip() if os.path.exists(os.path.join(d, 'host')) else '-'
        log = ''
        try:
            log = open(os.path.join(d, 'log'), errors='replace').read()
        except OSError:
            pass
        deaths = {}
        for m in DEATH.finditer(log):
            deaths.setdefault(m.group(1), []).append(m.group(2))
        dm = DET.findall(log)
        det, ticks = (dm[-1][0], int(dm[-1][1])) if dm else ('-', None)
        res = sorted(glob.glob(os.path.join(d, 'out', 'sweep', '*.json')))
        r = None
        if res:
            try:
                r = json.load(open(res[0]))
            except ValueError:
                r = None
        test = (r or {}).get('test') or script.split('/')[-1].removesuffix('.js')
        T = tests.setdefault(test, {'k': 0, 'n': 0, 'lines': 0, 'nores': 0, 'cls': {}, 'tags': {}, 'game': [], 'wall': [], 'hosts': {}, 'who': {}})
        T['lines'] += 1
        wall_s = int(st.get('wall_s', 0))
        hk = 'pc' if host == 'pc' else 'vps'
        T['hosts'][hk] = T['hosts'].get(hk, 0) + 1
        game = ticks / 20 if ticks else ((r or {}).get('sec') or None)
        if game:
            T['game'].append(game)
        if wall_s:
            T['wall'].append(wall_s)
        if r is None:
            T['nores'] += 1; T['n'] += 1
            rc = st.get('rc', '?')
            capped = rc in ('124', '137') and int(st.get('wall_s', 0)) >= int(st.get('cap_s', 1 << 30))
            c = 'NO_RESULT: ' + ('wall cap' if capped else f'exit {rc} (killed: out of memory?)' if rc == '137' else f'exit {rc}' if st else 'did not run')
            T['cls'][c] = T['cls'].get(c, 0) + 1; T['who'].setdefault(c, []).append(name)
            passed = '-'
        else:
            hosts[hk] += 1
            trials = r.get('trials') or []
            k = sum(1 for t in trials if t.get('ok'))
            T['k'] += k; T['n'] += len(trials)
            passed = f'{k}/{len(trials)}'
            for t in trials:
                if t.get('ok'):
                    continue
                cl = classes(t.get('detail'), deaths.get(t.get('bot'), []))
                T['cls'][cl[0]] = T['cls'].get(cl[0], 0) + 1
                T['who'].setdefault(cl[0], []).append(f"{name}/{t.get('bot')}")
                for c in cl[1:]:
                    T['tags'][c] = T['tags'].get(c, 0) + 1
        rows.append((test, name, host, seed, xz, ' '.join(args), st.get('rc', '-'), passed, f'{game:.0f}' if game else '-', wall_s or '-',
                     f'{game / wall_s:.1f}' if game and wall_s else '-', det, (script, seed, xz, tuple(args))))
    P = print
    P(f'# sweep {os.path.basename(out)}  commit {sha[:8]}  lines {len(lines)}  wall {wall} s  PC: {pc_state}')
    if os.path.exists(os.path.join(out, 'jobs.cut')):
        P(f"# NOTE: VPS slots cut for memory: {open(os.path.join(out, 'jobs.cut')).read().strip()}")
    if pc_state != 'ok':
        P(f'# NOTE: the PC was not used ({pc_state}): every line ran on the VPS')
    for test in sorted(tests):
        T = tests[test]
        lo, hi = wilson(T['k'], T['n'])
        g, w = T['game'], T['wall']
        P(f"\n== {test}: {T['k']}/{T['n']} trials passed ({100 * T['k'] / T['n'] if T['n'] else 0:.0f} %, Wilson 95 % {100 * lo:.0f}-{100 * hi:.0f} %), "
          f"{T['lines']} lines ({T['nores']} without result), hosts {' '.join(f'{h} {c}' for h, c in sorted(T['hosts'].items()))}")
        if g:
            P(f'   game s median {statistics.median(g):.0f} max {max(g):.0f}' + (f' | wall s median {statistics.median(w):.0f} max {max(w)} | game/wall {sum(g) / sum(w):.1f}x' if w else ''))
        for c, k in sorted(T['cls'].items(), key=lambda x: (-x[1], x[0])):
            who = T['who'][c]
            P(f'   FAIL {k:3d}  {c}   [{", ".join(who[:4])}{", ..." if len(who) > 4 else ""}]')
        for c, k in sorted(T['tags'].items(), key=lambda x: (-x[1], x[0])):
            P(f'   also {k:3d}  {c}')
    P('\n# lines: test name host seed x,z args | rc passed game_s wall_s game/wall det')
    for r in sorted(rows, key=lambda r: (r[0], r[1])):
        P(f'{r[0]:10s} {r[1]:18s} {r[2]:5s} {r[3]:>21s} {r[4]:>9s} {r[5][:50]:50s} | {r[6]:>3s} {r[7]:>5s} {r[8]:>6s} {str(r[9]):>5s} {r[10]:>5s} {r[11]}')
    # determinism: the same line (script, seed, spawn, args) run more than once
    groups = {}
    for r in rows:
        if r[11] != '-':
            groups.setdefault(r[12], []).append(r)
    same = [g for g in groups.values() if len(g) > 1]
    if same:
        P('\n# determinism: the same line on several runs ([det] = hash of every packet both ways)')
        for g in same:
            hs = {r[11] for r in g}
            P(f"{'SAME' if len(hs) == 1 else 'DIFF'} {g[0][0]} seed {g[0][3]}: " + ', '.join(f'{r[1]}@{r[2]} {r[11]}' for r in g))
    res = hosts['vps'] + hosts['pc']
    P(f"{'SWEEP-INCOMPLETE' if missing else 'SWEEP-OK'} results={res} vps={hosts['vps']} pc={hosts['pc']} wall_s={wall}" + (f' missing={missing}' if missing else ''))


if __name__ == '__main__':
    if len(sys.argv) in (7, 8) and sys.argv[1] == 'expand' and sys.argv[7:] in ([], ['force']):
        expand(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], int(sys.argv[6]), sys.argv[7:] == ['force'])
    elif len(sys.argv) == 3 and sys.argv[1] == 'report':
        report(sys.argv[2])
    else:
        raise SystemExit(__doc__)
