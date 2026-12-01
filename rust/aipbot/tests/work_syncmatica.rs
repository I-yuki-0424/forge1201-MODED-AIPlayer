//! L3 parity of the Syncmatica client (net::syncmatica) with src/transport/syncmatica.js against scripted servers (scripts/bot/work_fixtures.js
//! `--only syncmatica`): every payload the client sends, every event, the placement list after every step.

mod work_common;
use work_common::*;

use aipbot::net::syncmatica::{self as sm, Event, Placement, Syncmatica};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
        .collect()
}
fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn o<T: std::fmt::Display>(v: &Option<T>) -> String {
    v.as_ref()
        .map(|x| x.to_string())
        .unwrap_or_else(|| "~".into())
}
fn pc(p: &Placement) -> String {
    [
        p.id.clone(),
        p.file_name.clone(),
        p.hash.clone(),
        o(&p.name),
        o(&p.owner),
        o(&p.owner_name),
        o(&p.last_modified_by),
        o(&p.last_modified_name),
        o(&p.litematic_version),
        o(&p.data_version),
        format!("{},{},{}", p.pos.0, p.pos.1, p.pos.2),
        p.dimension.clone(),
        p.rotation.clone(),
        p.mirror.clone(),
        p.sub_regions
            .iter()
            .map(|q| {
                format!(
                    "{}@{},{},{}@{}@{}",
                    q.name, q.pos.0, q.pos.1, q.pos.2, q.rotation, q.mirror
                )
            })
            .collect::<Vec<_>>()
            .join(";"),
    ]
    .join("|")
}

#[test]
fn syncmatica_sessions_equal_js() {
    let f = fixture("work_syncmatica.json.gz");
    let mut bad = Vec::new();
    for (run, steps) in f.get("runs").items().iter().enumerate() {
        let mut c = Syncmatica::default();
        for (k, st) in steps.items().iter().enumerate() {
            let step = st.at(0);
            let mut sent: Vec<String> = Vec::new();
            let mut prom: Vec<String> = Vec::new();
            c.events.clear();
            match s(step.at(0)).as_str() {
                "in" => c.receive(&hex(&s(step.at(1))), &mut |b| sent.push(to_hex(b))),
                "fetch" => {
                    let id = s(step.at(1));
                    match c.fetch(&id) {
                        Ok(Some(p)) => sent.push(to_hex(&p)),
                        Ok(None) => {}
                        Err(e) => prom.push(format!("downloadFailed:{id}:{e}")),
                    }
                }
                "hash" => {
                    if let Some(p) = c.placements.get_mut(&s(step.at(1))) {
                        p.hash = s(step.at(2));
                    }
                }
                "share" => {
                    let file = hex(&s(step.at(1)));
                    let name = s(step.at(2));
                    let owner = "734c8e10-06c7-37ad-9971-6f79965693a1".to_string();
                    let p = Placement {
                        file_name: format!("{name}.litematic"),
                        name: Some(name),
                        owner: Some(owner.clone()),
                        owner_name: Some("Seia_Y".into()),
                        last_modified_by: Some(owner),
                        last_modified_name: Some("Seia_Y".into()),
                        litematic_version: Some(7),
                        data_version: Some(0),
                        pos: (
                            step.at(3).num().unwrap() as i32,
                            step.at(4).num().unwrap() as i32,
                            step.at(5).num().unwrap() as i32,
                        ),
                        dimension: "minecraft:overworld".into(),
                        rotation: "NONE".into(),
                        mirror: "NONE".into(),
                        ..Default::default()
                    };
                    let id = format!(
                        "00000000-0000-4000-8000-{:012}",
                        step.at(6).num().unwrap() as u64
                    );
                    match c.share(&id, file, p) {
                        Ok(payload) => sent.push(to_hex(&payload)),
                        Err(e) => prom.push(format!("uploadFailed:{e}")),
                    }
                }
                o => panic!("unknown step {o}"),
            }
            let mut events = Vec::new();
            for e in c.events.drain(..) {
                match e {
                    Event::Ready(l) => events.push(format!(
                        "ready:{}",
                        l.iter().map(pc).collect::<Vec<_>>().join("#")
                    )),
                    Event::Placement(p) => events.push(format!("placement:{}", pc(&p))),
                    Event::Removed(id) => events.push(format!("removed:{id}")),
                    Event::Message { ty, text } => events.push(format!("message:{ty}|{text}")),
                    Event::Log(s) => events.push(format!("log:{s}")),
                    Event::ErrorPacket { ty, why } => events.push(format!("error:{ty}|{why}")),
                    Event::Downloaded { id, file } => {
                        prom.push(format!("downloaded:{id}:{}", sm::hash_of(&file)))
                    }
                    Event::DownloadFailed { id, why } => {
                        prom.push(format!("downloadFailed:{id}:{why}"))
                    }
                    Event::Uploaded { id, already } => {
                        prom.push(format!("uploaded:{id}:{already}"))
                    }
                    Event::UploadFailed { id, why } => {
                        prom.push(format!("uploadFailed:{id}:{why}"))
                    }
                }
            }
            let list = c.placements.values().map(pc).collect::<Vec<_>>().join("#");
            let strs = |j: &aipbot::proto::json::Json| j.items().iter().map(s).collect::<Vec<_>>();
            let label = format!("syncmatica run {run} step {k} {}", s(step.at(0)));
            if sent != strs(st.at(1)) {
                bad.push(format!(
                    "{label} sent:\n   js   {:?}\n   rust {sent:?}",
                    strs(st.at(1))
                ));
            }
            if events != strs(st.at(2)) {
                bad.push(format!(
                    "{label} events:\n   js   {:?}\n   rust {events:?}",
                    strs(st.at(2))
                ));
            }
            if prom != strs(st.at(3)) {
                bad.push(format!(
                    "{label} outcomes:\n   js   {:?}\n   rust {prom:?}",
                    strs(st.at(3))
                ));
            }
            if list != s(st.at(4)) {
                bad.push(format!(
                    "{label} placements:\n   js   {}\n   rust {list}",
                    s(st.at(4))
                ));
            }
            if (c.ready as u8 as f64) != st.at(5).num().unwrap() {
                bad.push(format!("{label} ready"));
            }
        }
    }
    report("syncmatica", &bad);
}
