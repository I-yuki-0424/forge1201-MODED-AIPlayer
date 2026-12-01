#!/usr/bin/env python3
"""A scripted policy for the RL episode check (scripts/bot/rl_episode.sh, docs/proposed/bot-rust/rl.md): the policy side of the DPOD file API
(PROTOCOL.md v1) answering one environment process. The action of (episode, step) is a pure function of the two numbers (its own seeded
generator), so the JS env and the Rust env get the same action sequence whatever their timing. Control level (`full` spec) or skill level
(`--skills`: candidate (episode * 7 + step * 3) mod (number of valid candidates), from the mask).

  rl_policy.py <root> <run_id> <spec_hash> [--skills] [--timeout S]
"""
import json, os, random, sys, time

KEYS = ['forward', 'back', 'left', 'right', 'jump', 'sprint', 'sneak', 'attack', 'use']


def action(ep, st):
    r = random.Random(ep * 100003 + st)
    a = {k: r.choice(['off', 'off', 'tap', 'hold']) for k in KEYS}
    a['attack'] = r.choice(['off', 'hold', 'hold'])
    if a['forward'] != 'off':
        a['back'] = 'off'
    if a['left'] != 'off':
        a['right'] = 'off'
    if a['sprint'] != 'off' and a['forward'] == 'off':
        a['sprint'] = 'off'
    if a['sprint'] != 'off':
        a['sneak'] = 'off'
    a['yaw_delta_deg'] = r.choice([-45, -15, 0, 0, 15, 45])
    a['pitch_delta_deg'] = r.choice([-15, 0, 15, 15])
    a['hotbar'] = r.choice([0, 0, 0, 1, 2])
    return a


def main():
    root, run_id, spec_hash = sys.argv[1:4]
    skills = '--skills' in sys.argv
    timeout = float(sys.argv[sys.argv.index('--timeout') + 1]) if '--timeout' in sys.argv else 900
    if run_id.startswith('@'):
        # the skill env names its run <base>-s<shard>-<time>; <root>/<base>.s<shard>.current holds the latest
        cur = os.path.join(root, run_id[1:])
        while not os.path.exists(cur):
            time.sleep(0.1)
        run_id = open(cur).read().strip()
    d = os.path.join(root, run_id)
    os.makedirs(d, exist_ok=True)
    src, dst = os.path.join(d, 'env_to_policy.jsonl'), os.path.join(d, 'policy_to_env.jsonl')
    pos, rest, seq, t0 = 0, b'', 0, time.time()
    out = open(dst, 'a')

    def send(m):
        nonlocal seq
        m.update(v=1, run_id=run_id, seq=seq, t=round(time.time(), 3))
        seq += 1
        out.write(json.dumps(m) + '\n')
        out.flush()

    while time.time() - t0 < timeout:
        try:
            with open(src, 'rb') as f:
                f.seek(pos)
                chunk = f.read()
        except FileNotFoundError:
            chunk = b''
        pos += len(chunk)
        buf = rest + chunk
        lines = buf.split(b'\n')
        rest = lines.pop()
        for line in lines:
            if not line:
                continue
            m = json.loads(line)
            if m.get('run_id') != run_id:
                continue
            if m['type'] == 'hello':
                send(dict(type='hello_ack', env_id=m['env_id'], accepted=True, action_spec_hash=spec_hash))
            elif m['type'] == 'obs':
                if m.get('terminated') or m.get('truncated'):
                    continue
                ep, st = m['episode'], m['step']
                if skills:
                    n = sum(1 for x in m['obs']['cand_mask'] if x)
                    act = {'candidate': (ep * 7 + st * 3) % max(n, 1)}
                else:
                    act = action(ep, st)
                send(dict(type='act', env_id=m['env_id'], episode=ep, step=st, action=act))
            elif m['type'] == 'bye':
                return 0
        time.sleep(0.003)
    print('policy: timeout', file=sys.stderr)
    return 1


if __name__ == '__main__':
    sys.exit(main())
