//! L3 parity of the work bot's part-3 pure parts with the JS originals (docs/proposed/bot-rust/work-bot.md section 8): the fixtures of
//! scripts/bot/work3_fixtures.js on 150 generated worlds of kinds: reflex.js `dropBelow` / `escapeCell`, gather.js `digPath` /
//! `withHeadroom`, portal.js `beside`. Every answer equal.

mod work_common;

use aipbot::proto::json::Json;
use aipbot::skills::runner::j;
use aipbot::skills::world::K;
use aipbot::work::bot::{journey, reflex};
use aipbot::work::jobs::gather;
use work_common::fixture;

struct W {
    x0: i32,
    y0: i32,
    z0: i32,
    nx: i32,
    ny: i32,
    nz: i32,
    k: Vec<u8>,
}
impl W {
    fn of(s: &Json) -> W {
        let n = |k: &str| s.get(k).num().unwrap_or(0.0) as i32;
        W {
            x0: n("x0"),
            y0: n("y0"),
            z0: n("z0"),
            nx: n("nx"),
            ny: n("ny"),
            nz: n("nz"),
            k: s.get("k").str().unwrap_or("").as_bytes().to_vec(),
        }
    }
    fn kind(&self, c: [i32; 3]) -> K {
        let (a, b, d) = (c[0] - self.x0, c[1] - self.y0, c[2] - self.z0);
        if a < 0 || b < 0 || d < 0 || a >= self.nx || b >= self.ny || d >= self.nz {
            return K::Unknown;
        }
        match self.k[((b * self.nz + d) * self.nx + a) as usize] {
            b'a' => K::Air,
            b's' => K::Solid,
            b'p' => K::Partial,
            b'w' => K::Water,
            b'l' => K::Liquid,
            b'd' => K::Danger,
            b'c' => K::Climb,
            _ => K::Unknown,
        }
    }
}
fn c3(v: &Json) -> [i32; 3] {
    [
        v.get("x").num().unwrap_or(0.0) as i32,
        v.get("y").num().unwrap_or(0.0) as i32,
        v.get("z").num().unwrap_or(0.0) as i32,
    ]
}
fn cells(v: &Option<Vec<[i32; 3]>>) -> String {
    match v {
        None => "null".into(),
        Some(v) => j::a(v.iter().map(|c| j::cell(*c)).collect()).to_string(),
    }
}
fn rec_cells(v: &Json) -> String {
    if v.is_null() {
        return "null".into();
    }
    j::a(v.items().iter().map(|c| j::cell(c3(c))).collect()).to_string()
}

#[test]
fn work3_pure_parts_equal_the_js() {
    let f = fixture("work3_l3.json.gz");
    let (mut n, mut bad) = (0u64, Vec::new());
    for wd in f.get("worlds").items() {
        let w = W::of(wd.get("world"));
        for c in wd.get("cases").items() {
            let (a, b) = (c3(c.get("a")), c3(c.get("b")));
            let max = c.get("max").num().unwrap_or(1.0) as usize;
            let limit = c.get("limit").num().unwrap_or(40.0) as i32;
            let r = c.get("r").num().unwrap_or(5.0) as i32;
            let mut k = |x: i32, y: i32, z: i32| w.kind([x, y, z]);
            let drop = reflex::drop_below(&mut k, a[0], a[1], a[2], limit);
            let rec = c.get("drop").num().map(|v| v as i32);
            n += 1;
            if drop != rec {
                bad.push(format!("dropBelow {a:?} {limit}: js {rec:?} rust {drop:?}"));
            }
            let esc = reflex::escape_cell(&mut k, a, r).map(|(c, d)| {
                j::o(vec![
                    ("x", j::i(i64::from(c[0]))),
                    ("y", j::i(i64::from(c[1]))),
                    ("z", j::i(i64::from(c[2]))),
                    ("d", j::n(d)),
                ])
                .to_string()
            });
            let rec = (!c.get("escape").is_null()).then(|| c.get("escape").to_string());
            n += 1;
            if esc != rec {
                bad.push(format!("escapeCell {a:?} r {r}: js {rec:?} rust {esc:?}"));
            }
            let mut kc = |x: [i32; 3]| w.kind(x);
            let core = gather::dig_path(&mut kc, a, max);
            n += 1;
            if cells(&core) != rec_cells(c.get("dig")) {
                bad.push(format!(
                    "digPath {a:?} max {max}: js {} rust {}",
                    rec_cells(c.get("dig")),
                    cells(&core)
                ));
            }
            if let Some(core) = &core {
                let h = gather::with_headroom(&mut kc, core, a);
                n += 1;
                if cells(&h) != rec_cells(c.get("head")) {
                    bad.push(format!(
                        "withHeadroom {a:?}: js {} rust {}",
                        rec_cells(c.get("head")),
                        cells(&h)
                    ));
                }
            }
            let bs = journey::beside_in(&mut kc, a, b);
            n += 1;
            if cells(&Some(bs.clone())) != rec_cells(c.get("beside")) {
                bad.push(format!(
                    "beside {a:?} from {b:?}: js {} rust {}",
                    rec_cells(c.get("beside")),
                    cells(&Some(bs))
                ));
            }
        }
    }
    eprintln!("work3 L3: {n} checks, {} differ", bad.len());
    assert!(
        bad.is_empty(),
        "{} differ, first: {:?}",
        bad.len(),
        &bad[..bad.len().min(5)]
    );
    assert!(n > 15000, "{n} checks");
}
