#!/usr/bin/env python3
"""Corpus statistics (docs/proposed/bot-rust/corpus.md "Measured"): per run the events by kind, the bytes (compressed, raw), the inbound and outbound
packet names by count, the recorder's own time against the process's CPU.

    python3 -I scripts/bot/corpus/stats.py /mnt/data/forgeaip-play/corpus/<run> [...]     one block of Markdown per run
    python3 -I scripts/bot/corpus/stats.py --total /mnt/data/forgeaip-play/corpus/corpus-*  plus the inbound names summed over all runs
"""
import collections
import gzip
import json
import os
import sys


def run_stats(d):
    kinds, inn, out, bad = collections.Counter(), collections.Counter(), collections.Counter(), collections.Counter()
    inb, outb = collections.Counter(), collections.Counter()
    gz = raw = files = 0
    proc = {}
    rec_ms = 0
    for f in sorted(os.listdir(d)):
        if not f.endswith('.evl.gz'):
            continue
        p = os.path.join(d, f)
        gz += os.path.getsize(p)
        files += f != '@process.evl.gz'
        with gzip.open(p, 'rt', encoding='utf-8') as fh:
            for line in fh:
                raw += len(line.encode())
                o = json.loads(line)
                e = o['e']
                kinds[e] += 1
                if e == 'in':
                    inn[(o['s'], o['n'])] += 1
                    inb[(o['s'], o['n'])] += len(o['b']) * 3 // 4
                elif e == 'out':
                    key = (o['s'], o.get('n', 'raw'))
                    out[key] += 1
                    outb[key] += len(o['b']) * 3 // 4
                elif e == 'bad':
                    bad[(o['s'], o['id'])] += 1
                elif e == 'stats':
                    if f == '@process.evl.gz':
                        proc = o
                    else:
                        rec_ms += o.get('recMs', 0)
    return dict(kinds=kinds, inn=inn, out=out, bad=bad, inb=inb, outb=outb, gz=gz, raw=raw, files=files, proc=proc, rec_ms=rec_ms)


def mb(n):
    return f'{n / 1e6:.1f} MB'


def block(name, s):
    print(f'### {name}\n')
    p = s['proc']
    cpu = p.get('cpuMs')
    rec = p.get('recMsAll', s['rec_ms'])
    print(f"{s['files']} connections, {mb(s['gz'])} compressed, {mb(s['raw'])} raw JSON; recorder {rec} ms"
          + (f" of {cpu} ms process CPU ({100 * rec / cpu:.1f} %), wall {p.get('wallMs', 0) / 1000:.0f} s" if cpu else ' (process stats missing: killed before exit)') + '\n')
    print('events: ' + ', '.join(f'{k} {v}' for k, v in s['kinds'].most_common()) + '\n')
    print('inbound: ' + ', '.join(f'{n} {v}' for (st, n), v in s['inn'].most_common(25) if st == 'play')
          + '; login/configuration: ' + ', '.join(f'{n} {v}' for (st, n), v in sorted(s['inn'].items()) if st != 'play') + '\n')
    print('outbound: ' + ', '.join(f'{n} {v}' for (st, n), v in s['out'].most_common(20) if st == 'play') + '\n')
    if s['bad']:
        print('parse failures (bad): ' + ', '.join(f'{st} id {i} x{v}' for (st, i), v in s['bad'].items()) + '\n')


def main(argv):
    total = '--total' in argv
    dirs = [a for a in argv if a != '--total']
    tot = collections.Counter()
    totb = collections.Counter()
    for d in dirs:
        if not os.path.isdir(d):
            continue
        s = run_stats(d)
        block(os.path.basename(d.rstrip('/')), s)
        tot.update(s['inn'])
        totb.update(s['inb'])
    if total and tot:
        print('### All runs: inbound packets by count (state, name, count, body bytes)\n')
        print('| state | packet | count | bytes |\n| :-- | :-- | --: | --: |')
        for (st, n), v in tot.most_common():
            print(f'| {st} | {n} | {v} | {totb[(st, n)]} |')


if __name__ == '__main__':
    main(sys.argv[1:])
