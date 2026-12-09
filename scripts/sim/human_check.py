#!/usr/bin/env python3
"""scripts/sim/human_check.py HOST PORT [SECONDS=75] [--respawn near|far]: a protocol-level 1.21.1 client that is as strict as the vanilla client where the Rust
server's front end could differ (docs/proposed/sim-real/unit-human.md): every configuration and chunk packet parsed to its last byte
(vanilla's PacketDecoder refuses a packet with bytes left over), every registry_data entry must carry its NBT (no select_known_packs means
the client has no pack to fill a bare entry from), the 11 synced registries present, the play login, a position (answered with
accept_teleportation + a move as the client does), game event 13, chunk batches answered with chunk_batch_received, keep_alive answered,
and no 30 s silence (the client's ReadTimeoutHandler). Exit 0 when everything held. Stdlib only.
--respawn (unit h-respawn, docs/proposed/sim-real/unit-h-respawn.md): at 8 s `/kill @s` (`far`: first `/tp` 400 blocks away, beyond the view),
health 0 answered with client_command PERFORM_RESPAWN, then the time until the vanilla client's ReceivingLevelScreen closes: the respawn packet,
game event 13 after it (LevelLoadStatusManager.loadingPacketsReceived) and the chunk at the new position held (WAITING_FOR_PLAYER_CHUNK; the
client keeps its chunks on a respawn in the same level, forget_level_chunk drops one); without event 13 the screen stays its 30 s.
Needs SIM_HUMAN=1 (chat commands run)."""
import socket, struct, sys, time, uuid

HOST, PORT = sys.argv[1], int(sys.argv[2])
ARGS = [a for a in sys.argv[3:] if not a.startswith("--")]
SECS = float(ARGS[0]) if ARGS else 75.0
RESPAWN = sys.argv[sys.argv.index("--respawn") + 1] if "--respawn" in sys.argv else None
SYNCED = {"minecraft:worldgen/biome", "minecraft:chat_type", "minecraft:trim_pattern", "minecraft:trim_material", "minecraft:wolf_variant",
          "minecraft:painting_variant", "minecraft:dimension_type", "minecraft:damage_type", "minecraft:banner_pattern", "minecraft:enchantment",
          "minecraft:jukebox_song"}
fails, notes = [], []
BIOME_NAMES, BIOMES = [], {}   # the worldgen/biome registry in packet order (a biome's wire id is its index); chunk (x, z) -> 24 sections x 64 ids


def vi(n):
    n &= 0xffffffff
    o = b""
    while True:
        b = n & 0x7f; n >>= 7
        o += bytes([b | (0x80 if n else 0)])
        if not n:
            return o


def st(s):
    b = s.encode(); return vi(len(b)) + b


class R:
    def __init__(s, b): s.b, s.i = b, 0
    def take(s, n):
        if s.i + n > len(s.b): raise ValueError(f"read past the end ({s.i}+{n} > {len(s.b)})")
        v = s.b[s.i:s.i + n]; s.i += n; return v
    def vi(s):
        n = k = 0
        while True:
            c = s.take(1)[0]; n |= (c & 0x7f) << (7 * k); k += 1
            if c < 0x80: return n - (1 << 32) if n >= 1 << 31 else n
            if k > 5: raise ValueError("varint too long")
    def u(s, f): return struct.unpack(">" + f, s.take(struct.calcsize(f)))[0]
    def s(s): return s.take(s.vi()).decode()
    def left(s): return len(s.b) - s.i


def nbt_payload(r, t, d=0):
    if d > 512: raise ValueError("nbt too deep")
    if t == 0: return
    if t in (1, 2, 3, 4, 5, 6): r.take({1: 1, 2: 2, 3: 4, 4: 8, 5: 4, 6: 8}[t]); return
    if t == 7: r.take(r.u("i")); return
    if t == 8: r.take(r.u("H")); return
    if t == 9:
        et, n = r.u("b"), r.u("i")
        for _ in range(n): nbt_payload(r, et, d + 1)
        return
    if t == 10:
        while True:
            et = r.u("b")
            if et == 0: return
            r.take(r.u("H")); nbt_payload(r, et, d + 1)
    if t == 11: r.take(4 * r.u("i")); return
    if t == 12: r.take(8 * r.u("i")); return
    raise ValueError(f"nbt tag type {t}")


def nbt(r):  # network NBT (1.20.2+): the root's type, no name
    t = r.u("b"); nbt_payload(r, t); return t


def container(r, single_max, direct_bits, cells, what):
    bits = r.u("B")
    if bits == 0:
        v = r.vi()
        if not 0 <= v < single_max: raise ValueError(f"{what} single value {v}")
        n = r.vi()
        if n != 0: raise ValueError(f"{what}: single value with {n} longs")
        return [v] * cells if what == "biomes" else None
    pal = None
    if (what == "blocks" and bits <= 8) or (what == "biomes" and bits <= 3):
        bits = max(bits, 4) if what == "blocks" else bits
        pal = []
        for _ in range(r.vi()):
            v = r.vi()
            if not 0 <= v < single_max: raise ValueError(f"{what} palette value {v}")
            pal.append(v)
    else:
        bits = direct_bits
    per = 64 // bits; need = (cells + per - 1) // per; n = r.vi()
    if n != need: raise ValueError(f"{what}: {n} longs for {bits} bits, vanilla expects {need}")
    if what != "biomes": r.take(8 * n); return None   # block states are only length-checked (450 chunks x 24 x 4096 cells is slow in Python)
    longs = [r.u("Q") for _ in range(n)]
    vals = [(longs[i // per] >> ((i % per) * bits)) & ((1 << bits) - 1) for i in range(cells)]
    if pal is not None: vals = [pal[v] if v < len(pal) else -1 for v in vals]
    if what == "biomes" and any(not 0 <= v < single_max for v in vals): raise ValueError("biome id outside the registry")
    return vals


def chunk(b):
    r = R(b); x, z = r.u("i"), r.u("i"); nbt(r)
    d = R(r.take(r.vi()))
    secs = []
    for _ in range(24):
        d.u("h"); container(d, 1 << 15, 15, 4096, "blocks")
        # Strategy.SECTION_BIOMES: the global palette is Mth.ceillog2(registry size) wide, ids below the registry size
        nb = max(len(BIOME_NAMES), 1)
        secs.append(container(d, nb, max((nb - 1).bit_length(), 1), 64, "biomes"))
    BIOMES[(x, z)] = secs
    if d.left(): raise ValueError(f"chunk {x},{z}: {d.left()} bytes after 24 sections")
    for _ in range(r.vi()): r.u("B"); r.u("h"); r.vi(); nbt(r)
    for _ in range(4): r.take(8 * r.vi())
    for _ in range(2):
        for _ in range(r.vi()):
            if r.vi() != 2048: raise ValueError("light array not 2048 bytes")
            r.take(2048)
    if r.left(): raise ValueError(f"chunk {x},{z}: {r.left()} bytes left over")
    return x, z


s = socket.create_connection((HOST, PORT), 10)
s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
buf = b""


def send(pid, body=b""):
    p = vi(pid) + body; s.sendall(vi(len(p)) + p)


def frame(timeout):
    global buf
    s.settimeout(timeout)
    while True:
        r = R(buf)
        try:
            n = r.vi()
            if r.left() >= n:
                f = buf[r.i:r.i + n]; buf = buf[r.i + n:]; return f
        except ValueError:
            pass
        d = s.recv(1 << 16)
        if not d: raise EOFError("server closed the connection")
        buf += d


name = "HumanCheck"
send(0x00, vi(767) + st(HOST) + struct.pack(">H", PORT) + vi(2))
send(0x00, st(name) + uuid.uuid3(uuid.NAMESPACE_OID, "OfflinePlayer:" + name).bytes)
state, t0 = "login", time.time()
regs, packs_asked, tags_n, got = {}, False, 0, {}
login = pos = ev13 = False
chunks, batches, kas, last, gap, tp = set(), 0, 0, time.time(), 0.0, 0
next_move = 0.0
cmd_sent = False
seq = []
held = set()                               # the chunks the client holds (chunk data adds, forget_level_chunk drops)
rs = {"stage": 0}                          # respawn: 0 wait, 1 tp sent, 2 kill sent, 3 respawn asked, 4 ready
try:
    while time.time() - t0 < SECS:
        try:
            f = frame(1.0)
        except socket.timeout:
            f = None
        now = time.time()
        if state == "play" and pos and now > next_move:
            send(0x1A, struct.pack(">dddB", *pos, 1)); next_move = now + 1
            if RESPAWN is None and not cmd_sent and now - t0 > 5: send(0x04, st("gamemode creative @s")); cmd_sent = True
            if RESPAWN and rs["stage"] == 0 and now - t0 > 8:
                if RESPAWN == "far": send(0x04, st(f"tp @s {pos[0] + 400:.1f} {pos[1] + 30:.1f} {pos[2]:.1f}")); rs["stage"] = 1; rs["tp"] = now
                else: rs["stage"] = 1; rs["tp"] = now - 5
            if RESPAWN and rs["stage"] == 1 and now - rs["tp"] > 5: send(0x04, st("kill @s")); rs["stage"] = 2; rs["kill"] = now; rs["held"] = len(held); rs["home"] = rs.get("home0") in held
        if rs["stage"] == 3 and "pos" in rs and "chunk" not in rs and (int(rs["at"][0]) >> 4, int(rs["at"][1]) >> 4) in held: rs["chunk"] = now
        if rs["stage"] == 3 and "ev13" in rs and "chunk" in rs: rs["stage"] = 4; rs["ready"] = now
        if rs["stage"] == 4 and now - rs["ready"] > 3: break
        if f is None:
            if now - last > 30: fails.append(f"silence of {now - last:.0f} s: the vanilla client's 30 s read timeout disconnects"); break
            continue
        gap, last = max(gap, now - last), now
        r = R(f); pid = r.vi()
        got[(state, pid)] = got.get((state, pid), 0) + 1
        if state == "login":
            if pid == 0x02:
                r.take(16); r.s()
                for _ in range(r.vi()):
                    r.s(); r.s()
                    if r.u("?"): r.s()
                strict = r.u("?"); notes.append(f"login success, strict_error_handling={strict}")
                if r.left(): fails.append("login success: bytes left")
                send(0x03); state = "config"
            elif pid == 0x00: fails.append("login disconnect: " + r.s()); break
            else: fails.append(f"login packet {pid:#x} not expected (offline mode, no compression)"); break
        elif state == "config":
            if pid == 0x07:
                rid = r.s(); n = r.vi(); bare = 0
                for _ in range(n):
                    k = r.s()
                    if rid == "minecraft:worldgen/biome": BIOME_NAMES.append(k.removeprefix("minecraft:"))
                    if r.u("?"): nbt(r)
                    else: bare += 1
                regs[rid] = n
                if bare and not packs_asked: fails.append(f"registry_data {rid}: {bare} entries without data and no select_known_packs")
            elif pid == 0x0E:
                packs_asked = True
                for _ in range(r.vi()): r.s(); r.s(); r.s()
                send(0x07, vi(1) + st("minecraft") + st("core") + st("1.21.1"))
            elif pid == 0x0C:
                notes.append("feature_flags " + ",".join(r.s() for _ in range(r.vi())))
            elif pid == 0x0D:
                for _ in range(r.vi()):
                    r.s()
                    for _ in range(r.vi()):
                        r.s(); tags_n += 1
                        for _ in range(r.vi()): r.vi()
            elif pid == 0x04: send(0x04, r.take(8))
            elif pid == 0x05: send(0x05, r.take(4))
            elif pid == 0x01: r.s(); r.take(r.left())
            elif pid == 0x02: fails.append("config disconnect"); break
            elif pid == 0x03:
                miss = SYNCED - set(regs)
                if miss: fails.append(f"registries never sent: {sorted(miss)}")
                notes.append(f"configuration: {len(regs)} registries ({sum(regs.values())} entries), {tags_n} tags, known packs asked: {packs_asked}")
                send(0x03); state = "play"
                # the client's settings and brand go in configuration on a real client; here after finish too (harmless, play ids)
            else:
                notes.append(f"config packet {pid:#x} not parsed"); r.take(r.left())
            if r.left(): fails.append(f"config packet {pid:#x}: {r.left()} bytes left over")
        else:
            if len(seq) < 40 and pid not in seq: seq.append(pid)
            try:
                if pid == 0x2B: login = True; r.take(r.left())
                elif pid == 0x40:
                    x, y, z, yaw, pitch, fl, tp = r.u("d"), r.u("d"), r.u("d"), r.u("f"), r.u("f"), r.u("b"), r.vi()
                    if fl: fails.append(f"position flags {fl} (relative) on the first teleport")
                    rs.setdefault("home0", (int(x) >> 4, int(z) >> 4))
                    if rs["stage"] == 3 and "respawn" in rs and "pos" not in rs: rs["pos"] = now; rs["at"] = (x, z)
                    pos = (x, y, z); send(0x00, vi(tp)); send(0x1B, struct.pack(">dddffB", x, y, z, yaw, pitch, 0))
                    notes.append(f"position {x:.2f} {y:.2f} {z:.2f} (teleport {tp}) at {now - t0:.1f} s")
                elif pid == 0x22:
                    e = r.u("B"); v = r.u("f"); ev13 |= e == 13
                    if e == 13 and rs["stage"] == 3 and "respawn" in rs and "ev13" not in rs: rs["ev13"] = now
                    if e == 3: notes.append(f"game mode changed to {v:.0f} at {now - t0:.1f} s (after /gamemode creative @s)")
                elif pid == 0x27: c = chunk(f[r.i:]); chunks.add(c); held.add(c); r.i = len(f)
                elif pid == 0x21: v = r.u("q"); held.discard((((v & 0xffffffff) ^ 0x80000000) - 0x80000000, v >> 32))
                elif pid == 0x5D:
                    hp = r.u("f"); r.vi(); r.u("f")
                    if hp <= 0 and rs["stage"] == 2:
                        rs["dead"] = now; send(0x09, vi(0)); rs["stage"] = 3; rs["asked"] = now
                elif pid == 0x47:
                    r.take(r.left())
                    if rs["stage"] == 3: rs["respawn"] = now
                elif pid == 0x3C:
                    r.take(r.left())
                    if rs["stage"] >= 2: rs.setdefault("combat_kill", now)
                elif pid == 0x0C: r.vi(); batches += 1; send(0x08, struct.pack(">f", 20.0))
                elif pid == 0x26: send(0x18, r.take(8)); kas += 1
                elif pid == 0x1D: fails.append("play disconnect"); break
                else: r.take(r.left())
                if r.left(): fails.append(f"play packet {pid:#x}: {r.left()} bytes left over")
            except ValueError as e:
                fails.append(f"play packet {pid:#x}: {e}")
except (EOFError, ConnectionError) as e:
    fails.append(f"connection ended after {time.time() - t0:.0f} s: {e}")
dur = time.time() - t0
if not login: fails.append("no play login")
if not pos: fails.append("no position")
if not ev13: fails.append("no game event 13 (level_chunks_load_start): the loading screen waits 30 s")
if not chunks: fails.append("no chunks")
if kas == 0 and dur > 40: fails.append("no keep_alive in 40 s")
if RESPAWN:
    a = rs.get("asked")
    def at(k): return f"{rs[k] - a:.2f} s" if k in rs and a else "never"
    if "kill" not in rs: fails.append("respawn: /kill never sent")
    elif a is None: fails.append("respawn: no health 0 after /kill @s")
    else:
        notes.append(f"respawn ({RESPAWN}): killed after {rs['dead'] - rs['kill']:.2f} s; from PERFORM_RESPAWN: respawn {at('respawn')}, position {at('pos')}, "
                     f"game event 13 {at('ev13')}, the chunk at the position held {at('chunk')}, level ready (event 13 + the chunk at the position) {at('ready')}; combat kill packet {'yes' if 'combat_kill' in rs else 'no'}; "
                     f"at the kill the client held {rs['held']} chunks, the join's chunk {'among them' if rs['home'] else 'not among them'}")
        if "ev13" not in rs: fails.append("respawn: no game event 13 after the respawn packet: the client's terrain screen stays 30 s")
        if "ready" not in rs: fails.append("respawn: the level never became ready")
        elif rs["ready"] - a > 5: fails.append(f"respawn: level ready only after {rs['ready'] - a:.1f} s")
for n in notes: print("note:", n)
if BIOMES and BIOME_NAMES:
    # the biome histogram (quart cells, all sections) of every chunk, and of the chunks within 3 of the spawn (the first teleport)
    def hist(keys):
        h = {}
        for k in keys:
            for sec in BIOMES[k]:
                for v in sec: h[BIOME_NAMES[v]] = h.get(BIOME_NAMES[v], 0) + 1
        return h
    show = lambda h: ", ".join(f"{k} {v}" for k, v in sorted(h.items(), key=lambda kv: -kv[1])[:8])
    print("biomes, all chunks:", show(hist(BIOMES)))
    if pos:
        sx, sz = int(pos[0]) >> 4, int(pos[2]) >> 4
        near = [k for k in BIOMES if abs(k[0] - sx) <= 3 and abs(k[1] - sz) <= 3]
        print(f"biomes within 3 chunks of ({pos[0]:.0f}, {pos[2]:.0f}):", show(hist(near)))
        sec = BIOMES.get((sx, sz))
        if sec:
            y = max(0, min(23, (int(pos[1]) + 64) >> 4)); q = (((int(pos[1]) + 64) & 15) >> 2) << 4 | ((int(pos[2]) & 15) >> 2) << 2 | ((int(pos[0]) & 15) >> 2)
            print("biome at the spawn position:", BIOME_NAMES[sec[y][q]])
print(f"connected {dur:.0f} s, {len(chunks)} chunks in {batches} batches, keep_alive answered {kas}, longest silence {gap:.1f} s, packet kinds {len(got)}")
print("first play packet ids:", " ".join(f"{p:#04x}" for p in seq))
for f_ in fails: print("FAIL:", f_)
print("RESULT:", "OK" if not fails else f"{len(fails)} failure(s)")
sys.exit(1 if fails else 0)
