//! L4 of the station builder on the corpus (FORMAT 7 builder kinds, docs/proposed/bot-rust/builder.md): every recorded build plan (`bplan`)
//! planned again and compared with the recorded units and supports, every recorded station choice (`bstation`) made again on the recorded
//! bot's world at its line (rec::follow drives the bot through the file) and compared with the recorded answer and diagnostics.
//! Reads AIPBOT_CORPUS (skips when absent); AIPBOT_L4_RUNS=a,b limits the runs.

use aipbot::bot::Kit;
use aipbot::data::Registry;
use aipbot::proto::json::Json;
use aipbot::rec::corpus::{self, Event};
use aipbot::rec::follow::Follow;
use aipbot::skills::l4::diff;
use aipbot::skills::world::Wv;
use aipbot::skills::Rules;
use aipbot::work::builder::l4::{plan_of_spec, plan_shape, replay_station};
use aipbot::work::builder::plan::Plan;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn files(root: &Path) -> Vec<PathBuf> {
    let filter: Vec<String> = std::env::var("AIPBOT_L4_RUNS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let mut runs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    runs.sort();
    let mut out = Vec::new();
    for run in runs {
        let name = run
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !run.is_dir() || !name.starts_with("corpus-") {
            continue;
        }
        if !filter.is_empty() && !filter.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        if let Ok((bots, _)) = corpus::run_files(&run) {
            out.extend(bots);
        }
    }
    out
}

#[derive(Default)]
struct Kind {
    n: u64,
    exact: u64,
    first: Vec<String>,
}
impl Kind {
    fn add(&mut self, ok: Option<String>, what: String) {
        self.n += 1;
        match ok {
            None => self.exact += 1,
            Some(d) => {
                if self.first.len() < 8 {
                    self.first.push(format!("{what}: {d}"));
                }
            }
        }
    }
}

#[test]
fn builder_l4_on_the_corpus() {
    let root = std::env::var("AIPBOT_CORPUS").unwrap_or_default();
    if root.is_empty() || !Path::new(&root).is_dir() {
        eprintln!("SKIP: no corpus (AIPBOT_CORPUS)");
        return;
    }
    let kit = Arc::new(Kit::new(Arc::new(Registry::vanilla())).expect("kit"));
    let rules = Rules::default();
    let (mut kp, mut ks, mut units) = (Kind::default(), Kind::default(), 0u64);
    let mut missing_reach = 0u64;
    for f in files(Path::new(&root)) {
        let name = f.display().to_string();
        let mut fl = Follow::new(&kit, &name, 0);
        let Ok(mut rd) = corpus::Reader::open(&f) else {
            continue;
        };
        let mut plans: HashMap<i64, Plan> = HashMap::new();
        while let Some(ev) = rd.next() {
            let Ok(ev) = ev else { break };
            let line = rd.line_no;
            if let Event::Hello(h) = &ev {
                let live = h.format >= 7 && fl.hello(h, &f, &kit).unwrap_or(false);
                if !live {
                    break;
                }
                continue;
            }
            fl.event(line, &ev);
            let Event::Other { kind, obj } = &ev else {
                continue;
            };
            match kind.as_str() {
                "bplan" => {
                    let id = obj.get("id").int().unwrap_or(0);
                    let spec = obj.get("spec");
                    match plan_of_spec(spec) {
                        Ok(p) => {
                            let rec = Json::Obj(vec![
                                ("units".into(), spec.get("units").clone()),
                                ("sups".into(), spec.get("sups").clone()),
                            ]);
                            kp.add(
                                diff(&rec, &plan_shape(&p), ""),
                                format!("{name}:{line} plan {id}"),
                            );
                            plans.insert(id, p);
                        }
                        Err(e) => kp.add(Some(e), format!("{name}:{line} plan {id}")),
                    }
                }
                "bunit" => units += 1,
                "bstation" => {
                    let Some(p) = plans.get(&obj.get("plan").int().unwrap_or(0)) else {
                        ks.add(Some("no plan".into()), format!("{name}:{line}"));
                        continue;
                    };
                    let mut w = Wv::of(&fl.bot, &rules);
                    let (got, dg, miss) = replay_station(p, &mut w, obj);
                    missing_reach += u64::from(miss);
                    let d = diff(obj.get("r"), &got, "r").or_else(|| {
                        if obj.get("diag").bool() == Some(true) {
                            diff(obj.get("dg"), &dg, "dg")
                        } else {
                            None
                        }
                    });
                    ks.add(d, format!("{name}:{line}"));
                }
                _ => {}
            }
        }
    }
    eprintln!(
        "builder L4: plan {}/{} exact, station {}/{} exact ({} units recorded, {} reach queries not in the recording)",
        kp.exact, kp.n, ks.exact, ks.n, units, missing_reach
    );
    for d in kp.first.iter().chain(&ks.first) {
        eprintln!("  {d}");
    }
    assert_eq!(kp.exact, kp.n, "plans differ");
    assert_eq!(ks.exact, ks.n, "station choices differ");
}
