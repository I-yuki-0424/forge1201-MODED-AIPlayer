//! Shared by tests/work_*.rs: fixture loading (written by scripts/bot/work_fixtures.js), canonical forms, comparison with a report of every difference.
#![allow(dead_code)]

use aipbot::build::state::St;
use aipbot::proto::json::Json;
use aipbot::work::js::Props;

pub fn fixture(name: &str) -> Json {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let gz = std::fs::read(&p)
        .unwrap_or_else(|e| panic!("{p}: {e} (scripts/bot/work_fixtures.js writes it)"));
    let raw = aipbot::zlib::gunzip(&gz).expect("gunzip");
    Json::parse(std::str::from_utf8(&raw).expect("utf8")).expect("json")
}

pub fn s(j: &Json) -> String {
    match j {
        Json::Str(s) => s.clone(),
        Json::Null => "null".into(),
        other => other.to_string(),
    }
}
pub fn jn(v: f64) -> Json {
    Json::Num(v)
}
pub fn obj(v: Vec<(&str, Json)>) -> Json {
    Json::Obj(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// [[k, v], ...] -> Props.
pub fn props_of(j: &Json) -> Props {
    j.items().iter().map(|e| (s(e.at(0)), s(e.at(1)))).collect()
}
/// "k=v;k=v".
pub fn props_c(p: &[(String, String)]) -> String {
    p.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(";")
}
/// "name[k=v;k=v]".
pub fn stc(st: &St) -> String {
    format!("{}[{}]", st.name, props_c(&st.props))
}

/// Structural equality (object keys in any order, numbers by value).
pub fn check(bad: &mut Vec<String>, label: &str, got: &Json, want: &Json) {
    if !same(got, want) {
        let (g, w) = (got.to_string(), want.to_string());
        let at = g
            .bytes()
            .zip(w.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(g.len().min(w.len()));
        let lo = at.saturating_sub(120);
        bad.push(format!(
            "{label}:\n   js   ...{}\n   rust ...{}",
            &w[lo.min(w.len())..(at + 200).min(w.len())],
            &g[lo.min(g.len())..(at + 200).min(g.len())]
        ));
    }
}
fn same(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Obj(x), Json::Obj(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && same(v, v2)))
        }
        (Json::Arr(x), Json::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| same(p, q))
        }
        (Json::Num(x), Json::Num(y)) => x == y || (x.is_nan() && y.is_nan()),
        // the JSON of a long is a decimal string on both sides
        (x, y) => x == y,
    }
}

pub fn report(what: &str, bad: &[String]) {
    if !bad.is_empty() {
        let n = bad.len();
        let shown: Vec<&String> = bad.iter().take(40).collect();
        panic!(
            "{what}: {n} differences\n{}",
            shown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

pub fn base64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let Some(v) = val(c) else { continue };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}
