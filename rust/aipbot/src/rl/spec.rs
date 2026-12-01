//! src/rl/action_spec.js: the closed control-level action space in the data-defined form of the DPOD file API (v1), its validation, the
//! per-tick key schedule and the hash DPOD compares in `hello_ack` (sha256 of the compact, key-sorted JSON with axis values as `%.6g`).

use super::js::{self, Json};
use super::sha256;

pub const KEY_MODES: [&str; 3] = ["off", "tap", "hold"];
/// Component names the controls can apply (controls.js); anything else is refused at start-up.
pub const KNOWN: [&str; 12] = [
    "forward",
    "back",
    "left",
    "right",
    "jump",
    "sprint",
    "sneak",
    "attack",
    "use",
    "yaw_delta_deg",
    "pitch_delta_deg",
    "hotbar",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Component {
    Key { name: String, modes: Vec<String> },
    Axis { name: String, values: Vec<f64> },
    Select { name: String, n: i64 },
}

impl Component {
    pub fn name(&self) -> &str {
        match self {
            Component::Key { name, .. }
            | Component::Axis { name, .. }
            | Component::Select { name, .. } => name,
        }
    }
    fn key(name: &str, modes: &[&str]) -> Component {
        Component::Key {
            name: name.into(),
            modes: modes.iter().map(|m| m.to_string()).collect(),
        }
    }
    fn axis(name: &str, values: &[f64]) -> Component {
        Component::Axis {
            name: name.into(),
            values: values.to_vec(),
        }
    }
    /// The value as JSON in the component's JS key order; `g6` writes axis values as `%.6g` strings (the hash's canonical form).
    fn to_json(&self, g6s: bool) -> Json {
        match self {
            Component::Key { name, modes } => js::obj(vec![
                ("kind", js::s("key")),
                ("name", js::s(name)),
                ("modes", js::strs(modes)),
            ]),
            Component::Axis { name, values } => js::obj(vec![
                ("kind", js::s("axis")),
                ("name", js::s(name)),
                (
                    "values",
                    if g6s {
                        Json::Arr(values.iter().map(|&v| Json::Str(g6(v))).collect())
                    } else {
                        js::nums(values)
                    },
                ),
            ]),
            Component::Select { name, n } => js::obj(vec![
                ("kind", js::s("select")),
                ("name", js::s(name)),
                ("n", js::int(*n)),
            ]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    Exclusive,
    Requires,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub kind: RuleKind,
    pub a: String,
    pub b: String,
}

fn rule(kind: RuleKind, a: &str, b: &str) -> Rule {
    Rule {
        kind,
        a: a.into(),
        b: b.into(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub name: String,
    pub version: i64,
    pub ticks_per_step: i64,
    pub components: Vec<Component>,
    pub rules: Vec<Rule>,
}

fn move_rules() -> Vec<Rule> {
    vec![
        rule(RuleKind::Exclusive, "forward", "back"),
        rule(RuleKind::Exclusive, "left", "right"),
        rule(RuleKind::Requires, "sprint", "forward"),
        rule(RuleKind::Exclusive, "sprint", "sneak"),
    ]
}

/// action_spec.js `full(ticksPerStep)`.
pub fn full(ticks_per_step: i64) -> Spec {
    let mut components: Vec<Component> = [
        "forward", "back", "left", "right", "jump", "sprint", "sneak", "attack", "use",
    ]
    .iter()
    .map(|n| Component::key(n, &KEY_MODES))
    .collect();
    components.push(Component::axis(
        "yaw_delta_deg",
        &[-45.0, -15.0, 0.0, 15.0, 45.0],
    ));
    components.push(Component::axis("pitch_delta_deg", &[-15.0, 0.0, 15.0]));
    components.push(Component::Select {
        name: "hotbar".into(),
        n: 10,
    });
    Spec {
        name: "botsystem_full".into(),
        version: 0,
        ticks_per_step,
        components,
        rules: move_rules(),
    }
}

/// action_spec.js `min(ticksPerStep)`.
pub fn min(ticks_per_step: i64) -> Spec {
    Spec {
        name: "botsystem_min".into(),
        version: 0,
        ticks_per_step,
        components: vec![
            Component::key("forward", &KEY_MODES),
            Component::key("jump", &KEY_MODES),
            Component::key("sprint", &["off", "hold"]),
            Component::key("attack", &["off", "hold"]),
            Component::axis("yaw_delta_deg", &[-30.0, 0.0, 30.0]),
        ],
        rules: vec![rule(RuleKind::Requires, "sprint", "forward")],
    }
}

/// action_spec.js `minPitch(ticksPerStep)`.
pub fn min_pitch(ticks_per_step: i64) -> Spec {
    let mut m = min(ticks_per_step);
    m.name = "botsystem_min_pitch".into();
    m.components
        .push(Component::axis("pitch_delta_deg", &[-15.0, 0.0, 15.0]));
    m
}

/// `SPECS[name](ticks)` (the keys in JS order: full, min, min_pitch).
pub const SPEC_NAMES: [&str; 3] = ["full", "min", "min_pitch"];
pub fn by_name(name: &str, ticks_per_step: i64) -> Option<Spec> {
    match name {
        "full" => Some(full(ticks_per_step)),
        "min" => Some(min(ticks_per_step)),
        "min_pitch" => Some(min_pitch(ticks_per_step)),
        _ => None,
    }
}

/// action_spec.js `g6`: Python's `%.6g` as JS computes it (`String(parseFloat(Number(v).toPrecision(6)))`).
pub fn g6(v: f64) -> String {
    js::number(js::parse_float(&js::to_precision(v, 6)))
}

impl Spec {
    /// The spec as JSON in its JS key order (what `hello.action_spec` carries).
    pub fn to_json(&self) -> Json {
        self.json(false)
    }
    fn json(&self, g6s: bool) -> Json {
        js::obj(vec![
            ("name", js::s(&self.name)),
            ("version", js::int(self.version)),
            ("ticks_per_step", js::int(self.ticks_per_step)),
            (
                "components",
                Json::Arr(self.components.iter().map(|c| c.to_json(g6s)).collect()),
            ),
            (
                "rules",
                Json::Arr(
                    self.rules
                        .iter()
                        .map(|r| {
                            js::obj(vec![
                                (
                                    "kind",
                                    js::s(match r.kind {
                                        RuleKind::Exclusive => "exclusive",
                                        RuleKind::Requires => "requires",
                                    }),
                                ),
                                ("a", js::s(&r.a)),
                                ("b", js::s(&r.b)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
    /// action_spec.js `specHash`.
    pub fn hash(&self) -> String {
        let canon = js::stringify_lossy(&sort_keys(&self.json(true)));
        sha256::hex(canon.as_bytes())
    }
}

/// action_spec.js `sortKeys` (Object.keys(...).sort(): code-unit order).
pub fn sort_keys(x: &Json) -> Json {
    match x {
        Json::Arr(a) => Json::Arr(a.iter().map(sort_keys).collect()),
        Json::Obj(m) => {
            let mut v: Vec<(String, Json)> =
                m.iter().map(|(k, e)| (k.clone(), sort_keys(e))).collect();
            v.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            Json::Obj(v)
        }
        _ => x.clone(),
    }
}

/// action_spec.js `checkSpec`.
pub fn check(spec: Spec) -> Result<Spec, String> {
    if spec.ticks_per_step < 1 {
        return Err("ticks_per_step must be >= 1".into());
    }
    for c in &spec.components {
        if !KNOWN.contains(&c.name()) {
            return Err(format!("unknown action component {}", c.name()));
        }
        if let Component::Key { name, modes } = c {
            if modes.iter().any(|m| m == "tap") && spec.ticks_per_step == 1 {
                return Err(format!("{name}: tap == hold at 1 tick"));
            }
        }
    }
    Ok(spec)
}

/// One validated action: the component values in the spec's order.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Mode(String),
    Num(f64),
}

/// An action as the policy sent it (key order kept, values as JSON).
pub type Action = Json;

fn in_domain(c: &Component, v: &Json) -> bool {
    match (c, v) {
        (Component::Key { modes, .. }, Json::Str(s)) => modes.iter().any(|m| m == s),
        (Component::Axis { values, .. }, Json::Num(x)) => values.contains(x),
        (Component::Select { n, .. }, Json::Num(x)) => {
            x.fract() == 0.0 && *x >= 0.0 && *x < *n as f64
        }
        _ => false,
    }
}

/// `String(array)` of keys (Array.prototype.join with ',').
fn join(v: &[&str]) -> String {
    v.join(",")
}

/// action_spec.js `validate`: exactly the spec's components, each inside its domain, no rule broken (the JS error texts).
pub fn validate(spec: &Spec, action: &Json) -> Result<(), String> {
    let names: Vec<&str> = spec.components.iter().map(|c| c.name()).collect();
    // Object.keys of what the policy sent (a primitive has its index keys or none; null / undefined throw)
    let got: Vec<String> = match action {
        Json::Obj(_) => js::keys(action).into_iter().map(str::to_string).collect(),
        Json::Arr(a) => (0..a.len()).map(|i| i.to_string()).collect(),
        Json::Str(s) => (0..s.encode_utf16().count())
            .map(|i| i.to_string())
            .collect(),
        Json::Null => return Err("Cannot convert undefined or null to object".into()),
        _ => Vec::new(),
    };
    let got: Vec<&str> = got.iter().map(String::as_str).collect();
    if got.len() != names.len() {
        return Err(format!("action keys {} != {}", join(&got), join(&names)));
    }
    for n in &names {
        let has = match action {
            Json::Obj(_) => action.has(n),
            Json::Str(s) => {
                return Err(format!(
                    "Cannot use 'in' operator to search for '{n}' in {s}"
                ))
            }
            // an array's own keys are its indices; no component is named by an index
            _ => false,
        };
        if !has {
            return Err(format!("action keys {} != {}", join(&got), join(&names)));
        }
    }
    for c in &spec.components {
        let v = action.get(c.name());
        if !in_domain(c, v) {
            return Err(format!(
                "{}={} outside its domain",
                c.name(),
                js::stringify_lossy(v)
            ));
        }
    }
    for r in &spec.rules {
        let on = |k: &str| !matches!(action.get(k), Json::Str(s) if s == "off");
        let (a, b) = (on(&r.a), on(&r.b));
        let broken = match r.kind {
            RuleKind::Exclusive => a && b,
            RuleKind::Requires => a && !b,
        };
        if broken {
            return Err(format!(
                "rule {}({},{}) violated",
                match r.kind {
                    RuleKind::Exclusive => "exclusive",
                    RuleKind::Requires => "requires",
                },
                r.a,
                r.b
            ));
        }
    }
    Ok(())
}

/// action_spec.js `keySchedule`: per tick, which keys are down (`off` never, `tap` on tick 0, `hold` always), keys in spec order.
pub fn key_schedule(spec: &Spec, action: &Json) -> Vec<Vec<(String, bool)>> {
    let keys: Vec<&str> = spec
        .components
        .iter()
        .filter(|c| matches!(c, Component::Key { .. }))
        .map(|c| c.name())
        .collect();
    (0..spec.ticks_per_step.max(0))
        .map(|t| {
            keys.iter()
                .map(|k| {
                    let down = match action.get(k).str() {
                        Some("tap") => t == 0,
                        Some("hold") => true,
                        _ => false,
                    };
                    (k.to_string(), down)
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/test_rl_env_pure.js 'spec hashes equal DPOD integrations/botsystem'
    #[test]
    fn spec_hashes_equal_dpod() {
        assert_eq!(
            full(4).hash(),
            "f085fbadb8ed23177e47c3fa326a975f92b6137fb0c23bbba34ed61d9501be50"
        );
        assert_eq!(
            min(4).hash(),
            "a2f361b997c9f85cd3e33e7591e2c9a6119c7fd7945446ecade12f9ce68cd6e3"
        );
        assert_eq!(
            min_pitch(4).hash(),
            "cd36d198ee6accff8732129686184d68d873d5b3d6625cb7ed2359c6ae341a2c"
        );
        assert_eq!(g6(15.0), "15");
        assert_eq!(g6(-45.0), "-45");
        assert_eq!(g6(0.5), "0.5");
    }

    /// 'action validation: closed domains, exact keys, rules'
    #[test]
    fn action_validation() {
        let spec = check(min(4)).expect("min");
        let noop = Json::parse(
            r#"{"forward":"off","jump":"off","sprint":"off","attack":"off","yaw_delta_deg":0}"#,
        )
        .expect("json");
        assert!(validate(&spec, &noop).is_ok());
        let with = |k: &str, v: Json| {
            let mut a = noop.clone();
            if let Json::Obj(m) = &mut a {
                for (kk, vv) in m.iter_mut() {
                    if kk == k {
                        *vv = v.clone();
                    }
                }
            }
            a
        };
        assert!(validate(&spec, &with("forward", js::s("tap2")))
            .unwrap_err()
            .contains("domain"));
        assert!(validate(&spec, &with("sprint", js::s("hold")))
            .unwrap_err()
            .contains("rule requires"));
        assert!(validate(&spec, &with("yaw_delta_deg", js::num(7.0)))
            .unwrap_err()
            .contains("domain"));
        assert!(
            validate(&spec, &Json::parse(r#"{"forward":"off"}"#).expect("j"))
                .unwrap_err()
                .contains("keys")
        );
        let mut bad = min(1);
        bad.components = full(1).components;
        assert!(check(bad).unwrap_err().contains("tap == hold"));
        let mut bad = min(4);
        bad.components = vec![Component::key("fly", &["off"])];
        assert!(check(bad).unwrap_err().contains("unknown action component"));
    }

    /// 'key schedule: off / tap (tick 0 only) / hold (every tick)'
    #[test]
    fn key_schedule_modes() {
        let spec = full(4);
        let mut kv: Vec<(&str, Json)> = Vec::new();
        for c in &spec.components {
            kv.push((
                c.name(),
                match c {
                    Component::Key { .. } => js::s("off"),
                    _ => js::num(0.0),
                },
            ));
        }
        let mut a = js::obj(kv);
        if let Json::Obj(m) = &mut a {
            for (k, v) in m.iter_mut() {
                if k == "forward" {
                    *v = js::s("hold");
                }
                if k == "jump" {
                    *v = js::s("tap");
                }
            }
        }
        let sch = key_schedule(&spec, &a);
        assert_eq!(sch.len(), 4);
        let col = |k: &str| -> Vec<bool> {
            sch.iter()
                .map(|t| t.iter().find(|(n, _)| n == k).is_some_and(|x| x.1))
                .collect()
        };
        assert_eq!(col("forward"), [true; 4]);
        assert_eq!(col("jump"), [true, false, false, false]);
        assert_eq!(col("attack"), [false; 4]);
    }
}
