//! What the service keeps across restarts, in the JS service's own file (`<data>/state.json`, service/index.js `save` / `restore`), so a
//! console can be switched between BOT_RUNTIME=js and rust on the same data: settings, seq, sites, placed, temps, bots, jobs. Construct,
//! build and pit jobs are rebuilt (construct.rs, resume.rs); entries of other kinds are kept as they were read and written back unchanged.
//! Conversions between the registries and their JSON are here (the JS shapes, key order included).

use crate::proto::json::Json;
use crate::skills::runner::j;
use crate::work::sites::{Site, SiteSpec, Sites};
use crate::work::temps::{AddSpec, Rec, Temps};
use crate::work::world::enderstorage::ColourArg;
use std::path::Path;

/// service/index.js `this.settings` at construction (the defaults), in its key order.
pub fn default_settings() -> Json {
    let b = j::b;
    let tp = j::o(vec![
        ("wooden", j::s("use_up")),
        ("stone", j::s("use_up")),
        ("iron", j::s("use_up")),
        ("golden", j::s("use_up")),
        ("diamond", j::s("keep")),
        ("netherite", j::s("keep")),
    ]);
    j::o(vec![
        ("autoKit", b(false)),
        ("retireWorn", b(true)),
        ("scripts", b(true)),
        ("resumeJobs", b(true)),
        ("defend", b(true)),
        ("glow", b(true)),
        ("directPickup", b(true)),
        ("discardWorn", b(true)),
        ("reflex", b(true)),
        ("forceFall", b(false)),
        ("forceKill", b(false)),
        ("autoRepair", b(true)),
        ("endDump", b(true)),
        ("bedrockExploit", b(false)),
        ("rawCommands", b(false)),
        ("stackJobs", b(true)),
        (
            "endDumpEnder",
            j::o(vec![
                ("left", j::s("white")),
                ("middle", j::s("white")),
                ("right", j::s("white")),
            ]),
        ),
        ("teleport", j::s("off")),
        ("tempBlock", j::s("")),
        ("unpackBoxes", b(false)),
        ("reachChunks", j::i(50)),
        ("experts", b(true)),
        ("router", b(true)),
        ("move3", b(true)),
        ("pitExpert", b(true)),
        ("toolPolicy", tp),
        (
            "display",
            j::o(vec![
                ("on", b(true)),
                ("paths", b(true)),
                ("lanes", b(true)),
                ("tags", b(true)),
            ]),
        ),
    ])
}

/// `{...a, ...b}` for objects (b's keys win in a's place; new keys after).
pub fn merge(a: Json, b: &Json) -> Json {
    j::merge(a, b.clone())
}

/// A site request / stored entry as JS reads it: every field `String(v)` (null = absent), coordinates as numbers.
pub fn site_spec(v: &Json) -> SiteSpec {
    let st = |k: &str| match v.get(k) {
        Json::Null => None,
        Json::Str(s) => Some(s.clone()),
        x => Some(x.to_string()),
    };
    let colour = |c: &Json| match c.num() {
        Some(n) => ColourArg::Index(n),
        None => ColourArg::Name(c.str().map_or_else(|| c.to_string(), str::to_string)),
    };
    SiteSpec {
        name: st("name"),
        x: v.get("x").num(),
        y: v.get("y").num(),
        z: v.get("z").num(),
        purpose: st("purpose"),
        tags: v.has("tags").then(|| {
            v.get("tags")
                .items()
                .iter()
                .map(|t| t.str().map_or_else(|| t.to_string(), str::to_string))
                .collect()
        }),
        dim: st("dim"),
        twin: st("twin"),
        leads: st("leads"),
        ender: match v.get("ender") {
            Json::Null => None,
            e => Some((
                colour(e.get("left")),
                colour(e.get("middle")),
                colour(e.get("right")),
                e.get("owner").str().map(str::to_string),
            )),
        },
        label: st("label"),
        via: st("via"),
    }
}

/// A site as sites.js stores and lists it: `{name, x, y, z, purpose, tags: [purpose], label?, via?, ender?, dim?, twin?, leads?}`.
pub fn site_json(s: &Site) -> Json {
    let mut o = vec![
        ("name", j::s(&s.name)),
        ("x", j::i(s.x.into())),
        ("y", j::i(s.y.into())),
        ("z", j::i(s.z.into())),
        ("purpose", j::s(&s.purpose)),
        ("tags", j::a(vec![j::s(&s.purpose)])),
    ];
    if let Some(l) = &s.label {
        o.push(("label", j::s(l)));
    }
    if let Some(v) = &s.via {
        o.push(("via", j::s(v)));
    }
    if let Some(f) = &s.ender {
        let mut e = vec![
            ("left", j::s(&f.left)),
            ("middle", j::s(&f.middle)),
            ("right", j::s(&f.right)),
        ];
        if let Some(ow) = &f.owner {
            e.push(("owner", j::s(ow)));
        }
        o.push(("ender", j::o(e)));
    }
    if let Some(d) = &s.dim {
        o.push(("dim", j::s(d)));
    }
    if let Some(t) = &s.twin {
        o.push(("twin", j::s(t)));
    }
    if let Some(l) = &s.leads {
        o.push(("leads", j::s(l)));
    }
    j::o(o)
}

/// A stored temps row (temps.js `load`).
pub fn add_spec(e: &Json) -> AddSpec {
    let st = |k: &str| e.get(k).str().map(str::to_string);
    AddSpec {
        dim: st("dim"),
        x: e.get("x").num().unwrap_or(f64::NAN),
        y: e.get("y").num().unwrap_or(f64::NAN),
        z: e.get("z").num().unwrap_or(f64::NAN),
        item: st("item"),
        kind: st("kind"),
        by: st("by"),
        job: st("job"),
        at: e.get("at").num(),
    }
}

/// A temps row as temps.js `toJSON` writes it: `{dim, x, y, z, item, kind, by, job, at}` (undefined fields left out).
pub fn rec_json(r: &Rec) -> Json {
    let mut o = vec![
        ("dim", j::s(&r.dim)),
        ("x", j::i(r.x.into())),
        ("y", j::i(r.y.into())),
        ("z", j::i(r.z.into())),
    ];
    if let Some(i) = &r.item {
        o.push(("item", j::s(i)));
    }
    o.push(("kind", j::s(&r.kind)));
    if let Some(b) = &r.by {
        o.push(("by", j::s(b)));
    }
    if let Some(jb) = &r.job {
        o.push(("job", j::s(jb)));
    }
    o.push(("at", j::n(r.at)));
    j::o(o)
}

/// What state.json holds.
#[derive(Clone, Debug, Default)]
pub struct Stored {
    pub settings: Json,
    pub seq: f64,
    pub sites: Vec<Json>,
    pub placed: Vec<[i32; 3]>,
    pub temps: Vec<Json>,
    /// (name, job)
    pub bots: Vec<(String, Json)>,
    /// kept as read (not ported)
    pub jobs: Vec<Json>,
}

/// The largest state.json read (bytes): a bigger file is not ours.
pub const MAX_STATE: u64 = 64 << 20;

/// Reads `<data>/state.json`; a missing or unreadable file is an empty state (as restore() does), a bad entry is skipped.
pub fn load(data: &Path) -> Stored {
    let f = data.join("state.json");
    let ok_size = std::fs::metadata(&f).is_ok_and(|m| m.len() <= MAX_STATE);
    let text = if ok_size {
        std::fs::read_to_string(&f).unwrap_or_default()
    } else {
        String::new()
    };
    let Ok(d) = Json::parse(&text) else {
        return Stored {
            settings: default_settings(),
            ..Stored::default()
        };
    };
    let placed = d
        .get("placed")
        .items()
        .iter()
        .filter_map(|k| {
            let s = k.str()?;
            let p: Vec<i32> = s.split(',').filter_map(|v| v.parse().ok()).collect();
            (p.len() == 3 && s.split(',').count() == 3).then(|| [p[0], p[1], p[2]])
        })
        .collect();
    let bots = d
        .get("bots")
        .items()
        .iter()
        .filter_map(|b| {
            let n = b.get("name").str()?;
            super::proto::bot_name_ok(n).then(|| (n.to_string(), b.get("job").clone()))
        })
        .collect();
    let settings = match d.get("settings") {
        x @ Json::Obj(_) => merge(default_settings(), x),
        _ => default_settings(),
    };
    Stored {
        settings,
        seq: d.get("seq").num().unwrap_or(0.0),
        sites: d.get("sites").items().to_vec(),
        placed,
        temps: d.get("temps").items().to_vec(),
        bots,
        jobs: d.get("jobs").items().to_vec(),
    }
}

/// The registries from what was stored.
pub fn registries(s: &Stored, temps: &mut Temps) -> Sites {
    let specs: Vec<SiteSpec> = s.sites.iter().map(site_spec).collect();
    let rows: Vec<AddSpec> = s.temps.iter().map(add_spec).collect();
    temps.load(&rows);
    Sites::new(&specs)
}

/// service/index.js `save()`'s object, in its key order.
pub fn to_json(
    settings: &Json,
    seq: f64,
    sites: &Sites,
    placed: &[[i32; 3]],
    temps: &Temps,
    bots: &[(String, Json)],
    jobs: &[Json],
) -> Json {
    let skip = placed.len().saturating_sub(300);
    j::o(vec![
        ("settings", settings.clone()),
        ("seq", j::n(seq)),
        (
            "sites",
            j::a(sites.list().into_iter().map(site_json).collect()),
        ),
        (
            "placed",
            j::a(
                placed[skip..]
                    .iter()
                    .map(|c| j::s(&format!("{},{},{}", c[0], c[1], c[2])))
                    .collect(),
            ),
        ),
        (
            "temps",
            j::a(temps.to_json().iter().map(rec_json).collect()),
        ),
        (
            "bots",
            j::a(
                bots.iter()
                    .map(|(n, jb)| j::o(vec![("name", j::s(n)), ("job", jb.clone())]))
                    .collect(),
            ),
        ),
        ("jobs", j::a(jobs.to_vec())),
    ])
}

/// Writes state.json as JS does (a temporary file, then a rename), mode 0600.
pub fn save(data: &Path, v: &Json) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let f = data.join("state.json");
    let tmp = data.join("state.json.tmp");
    {
        let mut o = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        o.write_all(v.to_string().as_bytes())?;
    }
    std::fs::rename(&tmp, &f)
}
