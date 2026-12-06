#!/usr/bin/env python3
"""Differential test comparator (docs/proposed/fabric-engine/dt.md): the real server's dumps (REAL_DIR/<id>.json, tools/dt-mod) against the
Rust server's (RUST.jsonl, `forgeaip-sim dt`), step by step.

  compare.py REAL_DIR RUST.jsonl REPORT.json [SCENARIO.json ...]

Every difference goes to REPORT.json: {"scenario", "step", "what" (the step kind), "kind" (time|block|be|be_missing|tick|fluid_tick|entity|
entity_missing|nbt|nbt_only_real|nbt_only_rust|error), "at" (x,y,z or type#rank), "key" (an NBT path), "real", "rust"}. A summary per scenario
goes to stdout. Entities are matched by type and rank in spawn order (no UUIDs); block states compare with properties sorted; numbers
compare exactly but for 1e-9 relative (JSON's float printing). NBT keys only one side writes are listed apart (nbt_only_*), since the Rust
server did not write every key vanilla saves; IGNORE holds the keys that are identity, not behaviour. With STRICT=1 in the environment
(unit SV2) the nbt_only_* entries count as differences of their scenario like any other: the saved key sets must be the same too.
"""
import json, os, sys, time

IGNORE = {"UUID", "id", "x", "y", "z", "keepPacked"}
STRICT = os.environ.get("STRICT", "") not in ("", "0")
ITEM_UNSEEDED = set()   # was {"Rotation"}: the items' Entity.random is seeded on both sides since unit DT6


def norm_state(s):
    if not s or "[" not in s: return s or "minecraft:air"
    n, p = s[:-1].split("[", 1)
    return n + "[" + ",".join(sorted(p.split(","))) + "]"


def num_eq(a, b):
    if isinstance(a, bool) or isinstance(b, bool): return a == b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return a == b or abs(a - b) <= 1e-9 * max(1.0, abs(a), abs(b))
    return a == b


def by_id(v):
    """A list of compounds with ids (attributes, modifiers) as a map by id: the real server writes AttributeMap's hash order."""
    if isinstance(v, list) and v and all(isinstance(x, dict) and "id" in x for x in v): return {str(x["id"]): x for x in v}
    return v


def deep(a, b, path, out):
    """Differences between two NBT trees as (kind, path, real, rust)."""
    if path.endswith("attributes") or path.endswith("modifiers"): a, b = by_id(a), by_id(b)
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(set(a) | set(b)):
            if k in IGNORE and not path: continue
            p = path + "." + k if path else k
            if k not in b: out.append(("nbt_only_real", p, a[k], None))
            elif k not in a: out.append(("nbt_only_rust", p, None, b[k]))
            else: deep(a[k], b[k], p, out)
        return
    if isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b): out.append(("nbt", path, a, b)); return
        for i, (x, y) in enumerate(zip(a, b)): deep(x, y, f"{path}[{i}]", out)
        return
    if not num_eq(a, b): out.append(("nbt", path, a, b))


def ranked(ents):
    seen, out = {}, {}
    for e in sorted(ents, key=lambda e: e.get("k", 0)):
        t = e.get("type", "?"); r = seen.get(t, 0); seen[t] = r + 1
        out[f"{t}#{r}"] = e
    return out


def tick_key(t):
    return (t.get("x"), t.get("y"), t.get("z"), t.get("i"))


def compare_step(sid, si, r, s, diffs):
    def add(kind, at, real, rust, key=None):
        diffs.append({"scenario": sid, "step": si, "what": r.get("what"), "kind": kind, "at": at, "key": key, "real": real, "rust": rust})
    if "error" in r or "error" in s: add("error", None, r.get("error"), s.get("error")); return
    if r.get("time") != s.get("time"): add("time", None, r.get("time"), s.get("time"))
    rb, sb = r.get("blocks", {}), s.get("blocks", {})
    for k in sorted(set(rb) | set(sb), key=lambda k: tuple(int(x) for x in k.split(","))):
        a, b = norm_state(rb.get(k)), norm_state(sb.get(k))
        if a != b: add("block", k, a, b)
    re_, se = r.get("bes", {}), s.get("bes", {})
    for k in sorted(set(re_) | set(se)):
        if k not in se or k not in re_: add("be_missing", k, (re_.get(k) or {}).get("id"), (se.get(k) or {}).get("id")); continue
        out = []; deep(re_[k], se[k], "", out)
        for kind, p, a, b in out: add(kind if kind != "nbt" else "be", k, a, b, p)
    for name, kind in (("ticks", "tick"), ("fluid_ticks", "fluid_tick")):
        rt = {tick_key(t): t for t in r.get(name, [])}; st = {tick_key(t): t for t in s.get(name, [])}
        for k in sorted(set(rt) | set(st), key=str):
            a, b = rt.get(k), st.get(k)
            if a is None or b is None or a.get("t") != b.get("t") or a.get("p") != b.get("p"):
                add(kind, f"{k[0]},{k[1]},{k[2]} {k[3]}", None if a is None else {"t": a.get("t"), "p": a.get("p")}, None if b is None else {"t": b.get("t"), "p": b.get("p")})
    ra, sa = ranked(r.get("entities", [])), ranked(s.get("entities", []))
    for k in sorted(set(ra) | set(sa)):
        if k not in sa or k not in ra:
            e = ra.get(k) or sa.get(k)
            add("entity_missing", k, (ra.get(k) or {}).get("nbt", {}).get("Pos"), (sa.get(k) or {}).get("nbt", {}).get("Pos")); continue
        a, b = ra[k]["nbt"], sa[k]["nbt"]
        if k.startswith("minecraft:item#"):
            # ItemEntity's yRot is drawn from its own Entity.random: seeded on both sides (item counter, unit DT6), so nothing is left out
            a = {x: y for x, y in a.items() if x not in ITEM_UNSEEDED}; b = {x: y for x, y in b.items() if x not in ITEM_UNSEEDED}
        out = []; deep(a, b, "", out)
        for kind, p, a, b in out: add(kind if kind != "nbt" else "entity", k, a, b, p)


def main():
    if len(sys.argv) < 4: print(__doc__); sys.exit(2)
    real_dir, rust_file, report = sys.argv[1:4]
    order = [json.load(open(f))["id"] for f in sys.argv[4:]]
    rust = {}
    for line in open(rust_file):
        line = line.strip()
        if line.startswith("{"):
            try: j = json.loads(line); rust[j["id"]] = j
            except Exception: pass
    ids = order or sorted(set(rust) | {f[:-5] for f in os.listdir(real_dir) if f.endswith(".json") and f != "done.json"})
    diffs, summary = [], []
    for sid in ids:
        rp = os.path.join(real_dir, sid + ".json")
        real = json.load(open(rp)) if os.path.exists(rp) else None
        mine = rust.get(sid)
        n0 = len(diffs)
        if real is None or mine is None:
            diffs.append({"scenario": sid, "step": None, "kind": "error", "real": "missing" if real is None else "ok", "rust": "missing" if mine is None else "ok"})
        else:
            rs, ss = real.get("steps", []), mine.get("steps", [])
            if len(rs) != len(ss): diffs.append({"scenario": sid, "step": None, "kind": "error", "real": f"{len(rs)} steps", "rust": f"{len(ss)} steps"})
            for i, (a, b) in enumerate(zip(rs, ss)): compare_step(sid, i, a, b, diffs)
        mine_d = diffs[n0:]
        behav = [d for d in mine_d if STRICT or not d["kind"].startswith("nbt_only")]
        first = min((d["step"] for d in behav if d["step"] is not None), default=None)
        kinds = {}
        for d in mine_d: kinds[d["kind"]] = kinds.get(d["kind"], 0) + 1
        n_only = sum(1 for d in mine_d if d["kind"].startswith("nbt_only"))
        summary.append({"scenario": sid, "steps": len(real.get("steps", [])) if real else 0, "differences": len(behav), "nbt_only": n_only, "first_step": first, "kinds": kinds})
    rep = {"time": time.strftime("%Y-%m-%dT%H:%M:%S"), "strict": STRICT, "real": os.path.abspath(real_dir), "rust": os.path.abspath(rust_file), "summary": summary, "differences": diffs}
    with open(report, "w") as f: json.dump(rep, f, indent=1)
    w = max([len(s["scenario"]) for s in summary] + [8])
    print(f"{'scenario':<{w}}  steps  diffs  nbt-only  first  kinds")
    for s in summary:
        status = "SAME" if s["differences"] == 0 else "DIFF"
        k = " ".join(f"{a}={b}" for a, b in sorted(s["kinds"].items()) if STRICT or not a.startswith("nbt_only"))
        print(f"{s['scenario']:<{w}}  {s['steps']:>5}  {s['differences']:>5}  {s['nbt_only']:>8}  {str(s['first_step']):>5}  {status} {k}")
    same = sum(1 for s in summary if s["differences"] == 0)
    how = "strict: NBT keys written by one side only count" if STRICT else "NBT keys written by one side only are not counted"
    print(f"{same}/{len(summary)} scenarios behave the same ({how}); report: {report}")


if __name__ == "__main__":
    main()
