//! L3 of the experts (docs/proposed/bot-rust/nav-experts.md): src/experts' pure parts against their JS originals on generated and recorded
//! inputs (tests/fixtures/experts_l3.jsonl.gz, written by scripts/bot/experts_fixtures.js), exactly: every float bit for bit, the
//! observations byte for byte. The models are the shipped files (models/experts/*.json), read from the repository at run time: without
//! it (scripts/bot/test.sh mounts only rust/) the model-dependent parts are skipped with a message; scripts/bot/experts_l3.sh mounts it.

use aipbot::experts::features::{self, Layout, Obs};
use aipbot::experts::jsx::{exp, Draws};
use aipbot::experts::move3::rules::{self as m3r, Kind, State, View};
use aipbot::experts::move3::{obs as m3o, policy as m3p, spec};
use aipbot::experts::pit::{model as pm, policy as pp};
use aipbot::experts::{policy as pol, route, Models};
use aipbot::proto::json::{b64_decode, Json};
use std::collections::HashMap;

fn lines(name: &str) -> Vec<Json> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let raw = std::fs::read(&p).expect("fixture");
    let text = aipbot::zlib::gunzip(&raw).expect("gunzip");
    String::from_utf8(text)
        .expect("utf8")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| Json::parse(l).expect("json"))
        .collect()
}
fn f(j: &Json) -> f64 {
    j.float().unwrap_or(f64::NAN)
}
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}
fn i(j: &Json) -> i64 {
    j.int().unwrap_or(i64::MIN)
}
fn c3(j: &Json) -> [i32; 3] {
    [i(j.at(0)) as i32, i(j.at(1)) as i32, i(j.at(2)) as i32]
}
fn bytes(j: &Json) -> Vec<u8> {
    b64_decode(j.str().expect("base64")).expect("base64")
}
fn f32s(j: &Json) -> Vec<f32> {
    bytes(j)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}
fn f64s(j: &Json) -> Vec<f64> {
    bytes(j)
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from_le_bytes(*c))
        .collect()
}
fn models() -> Option<&'static Models> {
    let m = Models::shared();
    if m.move3().is_none() {
        eprintln!(
            "SKIP: no models at {} (scripts/bot/experts_l3.sh mounts the repository)",
            m.dir().display()
        );
        return None;
    }
    Some(m)
}

#[test]
fn exp_is_v8s() {
    let mut n = 0;
    for l in lines("experts_l3.jsonl.gz") {
        if l.get("t").str() != Some("exp") {
            continue;
        }
        for (v, r) in l.get("v").items().iter().zip(l.get("r").items()) {
            let (v, r) = (f(v), f(r));
            assert!(same(exp(v), r), "exp({v:e}) = {:e}, JS {r:e}", exp(v));
            n += 1;
        }
    }
    assert!(n > 4000, "{n}");
}

/// tests/test_move3_pure.js's window view (outside it: rock horizontally, air vertically)
struct Win {
    x0: i32,
    y0: i32,
    z0: i32,
    nx: i32,
    ny: i32,
    nz: i32,
    data: Vec<u8>,
    bx: [i32; 6],
    bots: Vec<[i32; 3]>,
}
impl View for Win {
    fn code(&mut self, x: i32, y: i32, z: i32) -> u8 {
        let (ii, jj, kk) = (x - self.x0, y - self.y0, z - self.z0);
        if jj < 0 || jj >= self.ny {
            return spec::AIR;
        }
        if ii < 0 || ii >= self.nx || kk < 0 || kk >= self.nz {
            return spec::ROCK;
        }
        self.data[((ii * self.ny + jj) * self.nz + kk) as usize]
    }
    fn in_box(&self, x: i32, y: i32, z: i32) -> bool {
        let b = self.bx;
        x >= b[0] && x <= b[1] && y >= b[2] && y <= b[3] && z >= b[4] && z <= b[5]
    }
    fn bots(&self) -> &[[i32; 3]] {
        &self.bots
    }
}
fn win(l: &Json) -> Win {
    let w = l.get("win");
    let b = l.get("box");
    Win {
        x0: i(w.get("x0")) as i32,
        y0: i(w.get("y0")) as i32,
        z0: i(w.get("z0")) as i32,
        nx: i(w.get("nx")) as i32,
        ny: i(w.get("ny")) as i32,
        nz: i(w.get("nz")) as i32,
        data: bytes(w.get("data")),
        bx: [0, 1, 2, 3, 4, 5].map(|k| i(b.at(k)) as i32),
        bots: l.get("bots").items().iter().map(c3).collect(),
    }
}
fn state(l: &Json) -> State {
    State {
        pos: c3(l.get("pos")),
        tgt: c3(l.get("tgt")),
        near: f(l.get("near")),
        near_y: f(l.get("nearY")),
        pack: f(l.get("pack")),
        hp: l.get("hp").float(),
        t: f(l.get("st")),
        since: f(l.get("since")),
        last: i(l.get("last")),
        visits: l
            .get("visits")
            .items()
            .iter()
            .map(|v| ((i(v.at(0)) as i32, i(v.at(1)) as i32), f(v.at(2))))
            .collect::<HashMap<_, _>>(),
    }
}
fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Move => "move",
        Kind::Place => "place",
        Kind::Dig => "dig",
        Kind::Pillar => "pillar",
        Kind::Descend => "descend",
        Kind::Wait => "wait",
    }
}

/// test_move3_pure.js (mask, observation, policy on the golden states and the trainer's check) and generated windows: rules, obs, logits,
/// act greedy / banned / sampled, fall, arrived, dist3.
#[test]
fn move3_rules_obs_policy() {
    let ls = lines("experts_l3.jsonl.gz");
    let (mut golden, mut gen, mut logits_n) = (0, 0, 0);
    let ms = models();
    for l in &ls {
        match l.get("t").str() {
            Some("move3") => {
                let scen = l.get("scen").str().unwrap_or("").to_string();
                let mut v = win(l);
                let s = state(l);
                let min_y = i(l.get("minY")) as i32;
                let res = m3r::results(&mut v, &s, min_y);
                for (a, (r, e)) in res.iter().zip(l.get("res").items()).enumerate() {
                    let cell = if e.at(2).is_null() {
                        None
                    } else {
                        Some(c3(e.at(2)))
                    };
                    assert!(
                        e.at(0).bool() == Some(r.valid)
                            && c3(e.at(1)) == r.pos
                            && cell == r.cell
                            && e.at(3).str() == Some(kind_name(r.kind)),
                        "{scen} action {}: rust {r:?}, JS {e}",
                        spec::ACTIONS[a]
                    );
                }
                let x = m3o::observe(&mut v, &s);
                let jx = f32s(l.get("obs"));
                assert_eq!(x.len(), jx.len());
                for (k, (a, b)) in x.iter().zip(&jx).enumerate() {
                    assert!(
                        a.to_bits() == b.to_bits(),
                        "{scen} obs[{k}]: rust {a}, JS {b}"
                    );
                }
                let fl = l.get("fall");
                let air = fl.get("air").int().map(|v| v as i32);
                let fr = m3r::fall(
                    &mut v,
                    i(fl.get("x")) as i32,
                    i(fl.get("y")) as i32,
                    i(fl.get("z")) as i32,
                    air,
                    i(fl.get("minY")) as i32,
                );
                let jr = fl.get("r");
                assert!(
                    i(jr.get("y")) as i32 == fr.y
                        && jr.get("dead").bool() == Some(fr.dead)
                        && i(jr.get("dmg")) as i32 == fr.dmg,
                    "{scen} fall: rust {fr:?}, JS {jr}"
                );
                assert_eq!(
                    l.get("arrived").bool(),
                    Some(m3r::arrived(s.pos, s.tgt, s.near, s.near_y))
                );
                assert!(same(f(l.get("dist3")), m3r::dist3(s.pos, s.tgt)));
                if let Some(ms) = ms {
                    let m = ms.move3().expect("move3");
                    let lg = m3p::logits(&m, &x);
                    for (a, (p, q)) in lg.iter().zip(l.get("logits").items()).enumerate() {
                        assert!(same(*p, f(q)), "{scen} logit {a}: rust {p:e}, JS {}", f(q));
                    }
                    let mask = res.map(|r| r.valid);
                    let none = [false; spec::NA];
                    let mut ban = [false; spec::NA];
                    for b in l.get("ban").items() {
                        ban[i(b) as usize] = true;
                    }
                    let mut d = Draws(Default::default());
                    assert_eq!(
                        m3p::act(&m, &x, &mask, &none, 0.0, &mut d).0 as i64,
                        i(l.get("greedy")),
                        "{scen} greedy"
                    );
                    assert_eq!(
                        m3p::act(&m, &x, &mask, &ban, 0.0, &mut d).0 as i64,
                        i(l.get("banned")),
                        "{scen} banned"
                    );
                    let mut d = Draws(l.get("draws").items().iter().map(f).collect());
                    let n0 = d.0.len();
                    assert_eq!(
                        m3p::act(&m, &x, &mask, &ban, f(l.get("temp")), &mut d).0 as i64,
                        i(l.get("sampled")),
                        "{scen} sampled"
                    );
                    assert_eq!(
                        d.0.len(),
                        0,
                        "{scen}: draws used {} of {n0}",
                        n0 - d.0.len()
                    );
                }
                if scen.starts_with("golden") {
                    golden += 1;
                } else {
                    gen += 1;
                }
            }
            Some("move3_logits") => {
                if let Some(ms) = ms {
                    let m = ms.move3().expect("move3");
                    let x = f32s(l.get("obs"));
                    for (p, q) in m3p::logits(&m, &x).iter().zip(l.get("logits").items()) {
                        assert!(same(*p, f(q)));
                    }
                    logits_n += 1;
                }
            }
            _ => {}
        }
    }
    eprintln!("move3: {golden} golden states, {gen} generated, {logits_n} trainer checks");
    assert!(golden >= 14 && gen >= 40);
}

fn grid(b: &[u8]) -> pm::Grid {
    let mut m = pm::grid();
    for x in 0..pm::N {
        for z in 0..pm::N {
            for y in 0..pm::H {
                m[x][z][y] = b[(x * pm::N + z) * pm::H + y] as i8;
            }
        }
    }
    m
}

/// test_pit_expert_pure.js (golden chunks) and generated chunks: observe, scores, choose with and without the model, with bans.
#[test]
fn pit_observe_scores_choose() {
    let ms = models();
    let (mut n, mut many) = (0, 0);
    for l in lines("experts_l3.jsonl.gz") {
        if l.get("t").str() != Some("pit") {
            continue;
        }
        let src = l.get("src").str().unwrap_or("").to_string();
        let m = grid(&bytes(l.get("m")));
        let bot = [
            i(l.get("bot").at(0)) as usize,
            i(l.get("bot").at(1)) as usize,
        ];
        let o = pm::observe(&pm::Input {
            m: &m,
            bot,
            t: f(l.get("st")),
            last_n: f(l.get("lastN")),
        })
        .expect("bot inside the chunk");
        let jm: Vec<bool> = l.get("mask").items().iter().map(|v| i(v) != 0).collect();
        assert_eq!(o.mask.to_vec(), jm, "{src} mask");
        let ji: Vec<i64> = l.get("idx").items().iter().map(i).collect();
        assert_eq!(
            o.idx.iter().map(|v| i64::from(*v)).collect::<Vec<_>>(),
            ji,
            "{src} idx"
        );
        let jf = f32s(l.get("feats"));
        for (k, (a, b)) in o.feats.iter().zip(&jf).enumerate() {
            assert!(
                a.to_bits() == b.to_bits(),
                "{src} feature {}/{}: rust {a}, JS {b}",
                k / pm::NF,
                k % pm::NF
            );
        }
        let jg = f32s(l.get("glob"));
        assert!(o
            .glob
            .iter()
            .zip(&jg)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert_eq!(o.cand.len(), l.get("cand").items().len());
        for (c, j) in o.cand.iter().zip(l.get("cand").items()) {
            assert!(
                i(j.get("x")) as usize == c.x
                    && i(j.get("z")) as usize == c.z
                    && i(j.get("depth")) as usize == c.depth
                    && i(j.get("n")) as usize == c.n
            );
        }
        let ban: Vec<usize> = l.get("ban").items().iter().map(|v| i(v) as usize).collect();
        assert_eq!(i64::from(pp::choose(None, &o, &[])), i(l.get("greedy")));
        assert_eq!(i64::from(pp::choose(None, &o, &ban)), i(l.get("greedyBan")));
        if let Some(ms) = ms {
            let net = ms.pit().expect("pit model");
            let sc = pp::scores(&net, &o.feats, &o.glob);
            for (k, (a, b)) in sc.iter().zip(l.get("scores").items()).enumerate() {
                assert!(same(*a, f(b)), "{src} score {k}: rust {a:e}, JS {:e}", f(b));
            }
            assert_eq!(
                i64::from(pp::choose(Some(&net), &o, &[])),
                i(l.get("choose"))
            );
            assert_eq!(
                i64::from(pp::choose(Some(&net), &o, &ban)),
                i(l.get("chooseBan"))
            );
        }
        n += 1;
        if o.cand.len() > 10 {
            many += 1;
        }
    }
    eprintln!("pit: {n} chunks ({many} with more than 10 candidates)");
    assert!(n >= 60 && many > 5);
}

/// test_experts_pure.js: the v2 experts (move, unstick) on their recorded observations: ctx, candidate rows, mask, logits, value, the
/// greedy and the sampled choice, inventory and targets.
#[test]
fn skill_experts_features_and_policy() {
    let Some(ms) = models() else { return };
    let layout: std::sync::Arc<Layout> = ms.layout().expect("features.json");
    let ls = lines("experts_l3.jsonl.gz");
    let vocab: HashMap<String, Vec<String>> = ls
        .iter()
        .filter(|l| l.get("t").str() == Some("vocab"))
        .map(|l| {
            (
                l.get("name").str().unwrap_or("").to_string(),
                l.get("vocab")
                    .items()
                    .iter()
                    .map(|v| v.str().unwrap_or("").to_string())
                    .collect(),
            )
        })
        .collect();
    let mut n = 0;
    for l in &ls {
        if l.get("t").str() != Some("skill") {
            continue;
        }
        let name = l.get("name").str().unwrap_or("");
        let m = ms.skill(name).expect("skill model");
        let names = &vocab[name];
        let o = Obs::from_json(l.get("obs"));
        let ctx = features::ctx(&layout, &o, names, &m.rel, m.anon).expect("ctx");
        let jc = f64s(l.get("ctx"));
        for (k, (a, b)) in ctx.iter().zip(&jc).enumerate() {
            assert!(same(*a, *b), "{name} ctx[{k}]: rust {a:e}, JS {b:e}");
        }
        let (cand, mask) =
            features::cands(&layout, &o, names, &m.rel, m.anon, m.actions.as_deref());
        let jd = f64s(l.get("cand"));
        assert_eq!(cand.len(), jd.len());
        for (k, (a, b)) in cand.iter().zip(&jd).enumerate() {
            assert!(same(*a, *b), "{name} cand[{k}]: rust {a:e}, JS {b:e}");
        }
        let jm: Vec<bool> = l
            .get("mask")
            .items()
            .iter()
            .map(|v| v.bool() == Some(true))
            .collect();
        assert_eq!(mask, jm);
        let (logits, value) = pol::forward(&m, &ctx, &cand, &mask);
        for (k, (a, b)) in logits.iter().zip(f64s(l.get("logits"))).enumerate() {
            assert!(same(*a, b), "{name} logit {k}: rust {a:e}, JS {b:e}");
        }
        assert!(same(value, f(l.get("value"))));
        let mut d = Draws(Default::default());
        assert_eq!(
            i64::from(pol::choose(&logits, &mask, false, &mut d)),
            i(l.get("greedy"))
        );
        for (dr, s) in l.get("draws").items().iter().zip(l.get("sampled").items()) {
            let mut d = Draws(vec![f(dr)].into());
            assert_eq!(i64::from(pol::choose(&logits, &mask, true, &mut d)), i(s));
        }
        let inv = features::inventory(&o);
        let ji = l.get("inv").items();
        assert_eq!(inv.len(), ji.len());
        for ((k, v), j) in inv.iter().zip(ji) {
            assert!(*k == i(j.at(0)) && same(*v, f(j.at(1))));
        }
        let (tg, g) = features::targets(&layout, &o, &m.rel, m.anon);
        assert_eq!(i64::from(g), i(l.get("tg").get("g")));
        assert!(tg
            .iter()
            .zip(f64s(l.get("tg").get("out")))
            .all(|(a, b)| same(*a, b)));
        n += 1;
    }
    eprintln!("skill experts: {n} recorded observations");
    assert!(n >= 20);
}

/// route/policy.js load and heuristicVector as flat vectors (the decision itself is aipcore::route, tested against the JS there).
#[test]
fn route_policy_vectors() {
    for l in lines("experts_l3.jsonl.gz") {
        if l.get("t").str() != Some("route") {
            continue;
        }
        let h = route::policy::heuristic(route::policy::HIDDEN);
        let jh = f64s(l.get("heuristic"));
        assert!(h.v.len() == jh.len() && h.v.iter().zip(&jh).all(|(a, b)| same(*a, *b)));
        let Some(ms) = models() else { return };
        let p = ms.route();
        assert_eq!(p.name, "rl");
        let jv = f64s(l.get("v"));
        assert!(p.v.len() == jv.len() && p.v.iter().zip(&jv).all(|(a, b)| same(*a, *b)));
        assert_eq!(p.hidden as i64, i(l.get("hidden")));
        assert!(p.model().is_some());
        return;
    }
    panic!("no route line in the fixture");
}

/// Loading refuses files that do not fit the code (policy.js `load` throws: 'file is for ...').
#[test]
fn loaders_refuse_misfits() {
    let bad = Json::parse(r#"{"kind":"move3","obs_dim":5,"na":19}"#).expect("json");
    assert!(m3p::load(&bad).is_err_and(|e| e.contains("file is for obs")));
    let bad = Json::parse(r#"{"kind":"pit","nf":3,"ng":3,"k":3}"#).expect("json");
    assert!(pp::load(&bad).is_err_and(|e| e.contains("file is for")));
    let bad = Json::parse(r#"{"kind":"route","dk":3,"dc":9}"#).expect("json");
    assert!(route::policy::load(&bad).is_err());
    let missing = Models::new(std::path::PathBuf::from("/nonexistent"));
    assert!(missing.move3().is_none() && missing.pit().is_none());
    assert_eq!(missing.route().name, "heuristic");
}
