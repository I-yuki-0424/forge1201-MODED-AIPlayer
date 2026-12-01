#!/usr/bin/env python3
"""Compares two env_to_policy.jsonl streams of the RL episode check (scripts/bot/rl_episode.sh, docs/proposed/bot-rust/rl.md): the JS env's and the
Rust env's. Messages are paired in order; the envelope's wall-clock `t` (and `run_id` when the runs differ) is set aside; every other field is
compared exactly, as the text JSON.stringify wrote (numbers digit for digit). Prints per field the messages that differ and the first values.

  rl_compare.py <js env_to_policy.jsonl> <rust env_to_policy.jsonl>
"""
import json, sys
from collections import Counter


def flat(x, p=''):
    if isinstance(x, dict):
        for k, v in x.items():
            yield from flat(v, f'{p}.{k}' if p else k)
    elif isinstance(x, list) and x and all(isinstance(e, (int, float)) and not isinstance(e, bool) for e in x):
        yield p, x
    elif isinstance(x, list):
        for i, v in enumerate(x):
            yield from flat(v, f'{p}[{i}]')
    else:
        yield p, x


def main():
    a = [l for l in open(sys.argv[1], encoding='utf8').read().split('\n') if l]
    b = [l for l in open(sys.argv[2], encoding='utf8').read().split('\n') if l]
    print(f'messages: js {len(a)}, rust {len(b)}')
    same_text, diffs, first = 0, Counter(), {}
    for i, (x, y) in enumerate(zip(a, b)):
        mx, my = json.loads(x), json.loads(y)
        for m in (mx, my):
            m.pop('t', None)
        if json.dumps(mx) == json.dumps(my):
            same_text += 1
            continue
        fx, fy = dict(flat(mx)), dict(flat(my))
        for k in sorted(set(fx) | set(fy)):
            if fx.get(k) != fy.get(k):
                key = k.split('[')[0] if not k.startswith('obs.') else k.split('[')[0]
                diffs[key] += 1
                first.setdefault(key, (i, mx.get('type'), mx.get('episode'), mx.get('step'), fx.get(k), fy.get(k)))
    print(f'equal messages (all fields but t): {same_text} of {min(len(a), len(b))}')
    for k, n in diffs.most_common():
        i, ty, ep, st, vx, vy = first[k]
        print(f'  {k}: {n} messages differ; first #{i} {ty} ep {ep} step {st}: js {json.dumps(vx)[:160]} | rust {json.dumps(vy)[:160]}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
