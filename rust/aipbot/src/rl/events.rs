//! src/rl/events.js: the structured event log (one JSON object per line, schema 1, correlated by run_id / episode / step; free text only as
//! a field of a typed event). Lines as JSON.stringify writes them (NaN becomes null, as in JS).

use super::js::{self, Json};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA: i64 = 1;

/// `new Date(ms).toISOString()`: "2026-12-02T03:55:01.123Z".
pub fn iso(ms: f64) -> String {
    let ms = ms.floor() as i64;
    let (secs, milli) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil from days (H. Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{milli:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// `Date.now()`
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| (d.as_millis() as f64).floor())
}

/// events.js `EventLog`.
pub struct EventLog {
    f: Option<File>,
    pub run_id: String,
    pub bot_id: Json,
    pub component: String,
    pub seq: i64,
}

impl EventLog {
    pub fn open(
        file: &Path,
        run_id: &str,
        bot_id: Json,
        component: &str,
    ) -> std::io::Result<EventLog> {
        Ok(EventLog {
            f: Some(OpenOptions::new().append(true).create(true).open(file)?),
            run_id: run_id.into(),
            bot_id,
            component: component.into(),
            seq: 0,
        })
    }

    /// The line of one event (`{schema, ts, seq, run_id, bot_id, component, level, event, ...payload}`: a payload key that is already there
    /// replaces its value in place, as an object spread does).
    pub fn line(&mut self, event: &str, payload: Json, level: &str, ms: f64) -> String {
        let mut kv: Vec<(String, Json)> = vec![
            ("schema".into(), js::int(SCHEMA)),
            ("ts".into(), js::s(&iso(ms))),
            ("seq".into(), js::int(self.seq)),
            ("run_id".into(), js::s(&self.run_id)),
            ("bot_id".into(), self.bot_id.clone()),
            ("component".into(), js::s(&self.component)),
            ("level".into(), js::s(level)),
            ("event".into(), js::s(event)),
        ];
        self.seq += 1;
        for (k, v) in payload.obj() {
            match kv.iter_mut().find(|(x, _)| x == k) {
                Some(e) => e.1 = v.clone(),
                None => kv.push((k.clone(), v.clone())),
            }
        }
        js::stringify_lossy(&Json::Obj(kv))
    }

    /// `emit(event, payload, level)`
    pub fn emit(&mut self, event: &str, payload: Json, level: &str) {
        let mut l = self.line(event, payload, level, now_ms());
        l.push('\n');
        if let Some(f) = self.f.as_mut() {
            let _ = f.write_all(l.as_bytes());
        }
    }

    pub fn close(&mut self) {
        self.f = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_dates() {
        assert_eq!(super::iso(0.0), "1970-01-01T00:00:00.000Z");
        assert_eq!(super::iso(1764647701123.0), "2025-12-02T03:55:01.123Z");
        assert_eq!(super::iso(951782400000.0), "2000-02-29T00:00:00.000Z");
    }
}
