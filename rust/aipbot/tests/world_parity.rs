//! World-store parity against prismarine-chunk 1.21.1 (docs/proposed/bot-rust/world.md "Parity"): the packets of
//! tests/fixtures/world-*.bin.gz (written by scripts/bot/world_fixtures.js) go through the store; at every checkpoint every cell,
//! biome and block entity of every loaded column must equal what mineflayer's handling on prismarine-chunk held.
//! Runs with one bot and with two bots receiving the same stream (either one primary, and the primary leaving mid-run).

use aipbot::world::{decode, BotId, Dim, Widths, World};
use std::path::PathBuf;

struct Expect {
    cols: Vec<Col>,
}
struct Col {
    cx: i32,
    cz: i32,
    states: Vec<u16>,
    biomes: Vec<u8>,
    entities: Vec<(u8, i32, u8, Vec<u8>)>,
}
enum Rec {
    Packet(String, Vec<u8>),
    Expect(Expect),
}

struct Cur<'a>(&'a [u8], usize);
impl Cur<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let s = &self.0[self.1..self.1 + n];
        self.1 += n;
        s
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
}

fn num(json: &str, k: &str) -> i64 {
    let at = json.find(&format!("\"{k}\":")).unwrap() + k.len() + 3;
    let end = json[at..].find([',', '}']).unwrap();
    json[at..at + end].parse().unwrap()
}

fn load(p: &PathBuf) -> (Dim, Vec<Rec>) {
    let raw = aipbot::zlib::gunzip(&std::fs::read(p).unwrap()).unwrap();
    let mut c = Cur(&raw, 0);
    let mut dim = None;
    let mut recs = Vec::new();
    while c.1 < raw.len() {
        let tag = c.u8();
        let n = c.u32() as usize;
        let body = c.take(n).to_vec();
        match tag {
            0 => {
                let j = String::from_utf8(body).unwrap();
                dim = Some(Dim {
                    min_y: num(&j, "minY") as i32,
                    height: num(&j, "height") as u32,
                    widths: Widths {
                        state_bits: num(&j, "stateBits") as u32,
                        biome_bits: num(&j, "biomeBits") as u32,
                    },
                });
            }
            1 => {
                let l = body[0] as usize;
                let name = String::from_utf8(body[1..1 + l].to_vec()).unwrap();
                recs.push(Rec::Packet(name, body[1 + l..].to_vec()));
            }
            2 => {
                let d = dim.unwrap();
                let ns = (d.height / 16) as usize;
                let mut b = Cur(&body, 0);
                let mut cols = Vec::new();
                for _ in 0..b.u32() {
                    let (cx, cz) = (b.i32(), b.i32());
                    let states = b
                        .take(ns * 4096 * 2)
                        .chunks(2)
                        .map(|w| u16::from_le_bytes([w[0], w[1]]))
                        .collect();
                    let biomes = b.take(ns * 64).to_vec();
                    let mut entities = Vec::new();
                    for _ in 0..b.u32() {
                        let (x, y, z) = (b.u8(), b.i32(), b.u8());
                        let n = b.u32() as usize;
                        entities.push((x, y, z, b.take(n).to_vec()));
                    }
                    cols.push(Col {
                        cx,
                        cz,
                        states,
                        biomes,
                        entities,
                    });
                }
                recs.push(Rec::Expect(Expect { cols }));
            }
            t => panic!("tag {t}"),
        }
    }
    (dim.unwrap(), recs)
}

fn feed(w: &World, bot: BotId, name: &str, body: &[u8]) {
    let r = match name {
        "map_chunk" => w.map_chunk(bot, body).map(|_| ()),
        "unload_chunk" => decode::unload_chunk(body).map(|(x, z)| {
            w.unload(bot, x, z);
        }),
        "block_change" => w.block_change(bot, body).map(|_| ()),
        "multi_block_change" => w.multi_block_change(bot, body).map(|_| ()),
        "tile_entity_data" => w.block_entity_data(bot, body).map(|_| ()),
        n => panic!("packet {n}"),
    };
    r.unwrap_or_else(|e| panic!("{name}: {e}"));
}

fn check(w: &World, viewer: BotId, e: &Expect, at: usize) -> u64 {
    assert_eq!(w.columns(), e.cols.len(), "checkpoint {at}: column count");
    let d = w.dim;
    let mut snap = w.snapshot_for(viewer);
    let mut cells = 0u64;
    for c in &e.cols {
        let mut bad = 0;
        for (k, &want) in c.states.iter().enumerate() {
            let (s, i) = (k / 4096, k % 4096);
            let (x, y, z) = (
                c.cx * 16 + (i & 15) as i32,
                d.min_y + (s * 16 + (i >> 8)) as i32,
                c.cz * 16 + ((i >> 4) & 15) as i32,
            );
            let got = snap.state(x, y, z);
            if got != Some(want as u32) {
                if bad < 5 {
                    eprintln!("checkpoint {at}: ({x},{y},{z}) rust {got:?} js {want}");
                }
                bad += 1;
            }
            if k % 97 == 0 {
                assert_eq!(w.state(x, y, z), got, "direct reader");
            }
            cells += 1;
        }
        assert_eq!(bad, 0, "checkpoint {at}: column {},{}", c.cx, c.cz);
        for (k, &want) in c.biomes.iter().enumerate() {
            let (s, i) = (k / 64, k % 64);
            let (x, y, z) = (
                c.cx * 16 + ((i & 3) * 4) as i32,
                d.min_y + (s * 16 + (i >> 4) * 4) as i32,
                c.cz * 16 + (((i >> 2) & 3) * 4) as i32,
            );
            assert_eq!(
                w.biome(x, y, z),
                Some(want as u32),
                "checkpoint {at}: biome at {x},{y},{z}"
            );
        }
        let mut got: Vec<_> = w
            .block_entities(c.cx, c.cz)
            .into_iter()
            .map(|b| (b.x, b.y, b.z, b.nbt.map(|n| n.to_vec()).unwrap_or_default()))
            .collect();
        got.sort_by_key(|t| (t.0, t.1, t.2));
        assert_eq!(
            got, c.entities,
            "checkpoint {at}: block entities of {},{}",
            c.cx, c.cz
        );
    }
    cells
}

fn fixtures() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
    if let Ok(c) = std::env::var("AIPBOT_CORPUS") {
        if let Ok(d) = std::fs::read_dir(PathBuf::from(c).join("world-fixtures")) {
            v.extend(d.flatten().map(|e| e.path()));
        }
    }
    v.retain(|p| {
        p.to_string_lossy().ends_with(".bin.gz")
            && p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("world-"))
    });
    v.sort();
    v
}

/// `order`: which bots receive each packet, in order; `leave`: (checkpoint index, bot) that leaves after that checkpoint.
fn run(
    p: &PathBuf,
    order: &[BotId],
    leave: Option<(usize, BotId)>,
) -> (u64, aipbot::world::Counts) {
    let (dim, recs) = load(p);
    let w = World::new(dim);
    let mut bots = order.to_vec();
    let (mut at, mut cells) = (0, 0);
    for r in &recs {
        match r {
            Rec::Packet(name, body) => {
                for &b in &bots {
                    feed(&w, b, name, body);
                }
            }
            Rec::Expect(e) => {
                for &b in &bots {
                    cells += check(&w, b, e, at);
                }
                if let Some((k, gone)) = leave {
                    if k == at {
                        w.release(gone);
                        bots.retain(|&b| b != gone);
                    }
                }
                at += 1;
            }
        }
    }
    assert!(at >= 3, "{}: {at} checkpoints", p.display());
    (cells, w.counts())
}

#[test]
fn prismarine_parity() {
    let fx = fixtures();
    assert!(!fx.is_empty(), "no world fixtures");
    for p in &fx {
        let (cells, c) = run(p, &[1], None);
        assert!(cells > 1_000_000);
        assert_eq!((c.chunks_shadowed, c.updates_shadowed), (0, 0));
        eprintln!("{}: one bot, {cells} cells equal, {c:?}", p.display());
    }
}

#[test]
fn prismarine_parity_two_bots_same_stream() {
    for p in &fixtures() {
        let (cells, c) = run(p, &[1, 2], None);
        assert!(c.chunks_shadowed > 0 && c.updates_shadowed > 0);
        eprintln!("{}: two bots, {cells} cells equal, {c:?}", p.display());
        run(p, &[2, 1], None);
    }
}

#[test]
fn prismarine_parity_primary_leaves() {
    for p in &fixtures() {
        // bot 1 is primary of everything and leaves after the second checkpoint: bot 2's handover logs take over
        let (cells, c) = run(p, &[1, 2], Some((1, 1)));
        assert!(c.promotions > 0 && c.replayed > 0);
        eprintln!(
            "{}: primary leaves, {cells} cells equal, {c:?}",
            p.display()
        );
    }
}

#[test]
fn negative_control_a_wrong_global_width_is_caught() {
    // the same packets read with a direct width of 14 instead of 15 must disagree with prismarine somewhere
    for p in &fixtures() {
        let (mut dim, recs) = load(p);
        dim.widths.state_bits -= 1;
        let w = World::new(dim);
        let mut bad = 0u64;
        for r in &recs {
            match r {
                Rec::Packet(name, body) => feed(&w, 1, name, body),
                Rec::Expect(e) => {
                    let mut s = w.snapshot();
                    for c in &e.cols {
                        for (k, &want) in c.states.iter().enumerate() {
                            let (sy, i) = (k / 4096, k % 4096);
                            let got = s.state(
                                c.cx * 16 + (i & 15) as i32,
                                dim.min_y + (sy * 16 + (i >> 8)) as i32,
                                c.cz * 16 + ((i >> 4) & 15) as i32,
                            );
                            bad += (got != Some(want as u32)) as u64;
                        }
                    }
                }
            }
        }
        assert!(bad > 1000, "{}: only {bad} cells differ", p.display());
    }
}
