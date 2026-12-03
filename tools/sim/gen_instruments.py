#!/usr/bin/env python3
"""NoteBlockInstrument of every 1.21.1 block (BlockBehaviour.Properties.instrument) from the decompiled Blocks.java -> data/instruments-1.21.1.txt
(one `name instrument` line per block whose instrument is not harp). Usage: python3 gen_instruments.py [/path/to/vanilla/1.21.1/src [out]]."""
import re, sys
src = (sys.argv[1] if len(sys.argv) > 1 else "/mnt/data/forgeaip-play/vanilla/1.21.1/src") + "/net/minecraft/world/level/block/Blocks.java"
t = open(src).read()
fields = {}                                   # FIELD -> (name, expression)
for m in re.finditer(r"public static final Block (\w+) = register\(\s*(?:\"(\w+)\"|net\.minecraft\.references\.Blocks\.(\w+)),", t):
    i, depth = m.end(), 1
    while depth:
        c = t[i]; depth += (c == "(") - (c == ")"); i += 1
    fields[m.group(1)] = (m.group(2) or m.group(3).lower(), t[m.end():i - 1])
# helpers whose body sets an instrument (log, netherStem, stainedGlass ...)
helpers = {h.group(1): h.group(2) for h in re.finditer(r"static Block (\w+)\([^)]*\) \{(.*?)\n\t\}", t, re.S)}
memo = {}
def inst(f):
    if f in memo: return memo[f]
    memo[f] = "harp"
    e = fields[f][1]
    k = re.search(r"NoteBlockInstrument\.(\w+)", e)
    if k: r = k.group(1).lower()
    else:
        r = "harp"
        c = re.search(r"of(?:Full|Legacy)Copy\((\w+)\)", e) or re.match(r"\s*(?:legacyStair|stair)\((\w+)\)", e)
        if c and c.group(1) in fields: r = inst(c.group(1))
        else:
            h = re.match(r"\s*(\w+)\(", e)
            if h and h.group(1) in helpers:
                k = re.search(r"NoteBlockInstrument\.(\w+)", helpers[h.group(1)])
                if k: r = k.group(1).lower()
    memo[f] = r
    return r
out = sorted((n, inst(f)) for f, (n, _) in fields.items() if inst(f) != "harp")
open(sys.argv[2] if len(sys.argv) > 2 else "data/instruments-1.21.1.txt", "w").write("".join(f"{n} {i}\n" for n, i in out))
print(len(fields), "blocks,", len(out), "not harp")
