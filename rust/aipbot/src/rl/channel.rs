//! src/rl/jsonl_channel.js: the append-only JSON-lines files of the DPOD file API. Each file has exactly one writer; the reader consumes only
//! up to the last '\n', so a half-written line is harmless. Messages are written as JSON.stringify writes them (js.rs), one write call per line.

use super::js::{self, Json};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// jsonl_channel.js `dumps(msg)`: one line; NaN and Infinity are refused (JSON.stringify would write null).
pub fn dumps(msg: &Json) -> Result<String, String> {
    let mut s = js::stringify(msg).map_err(|_| "non-finite number in message".to_string())?;
    s.push('\n');
    Ok(s)
}

/// jsonl_channel.js `LineWriter`.
pub struct LineWriter {
    f: File,
}

impl LineWriter {
    pub fn open(file: &Path) -> std::io::Result<LineWriter> {
        Ok(LineWriter {
            f: OpenOptions::new().append(true).create(true).open(file)?,
        })
    }
    /// One message as one write on the append-mode file.
    pub fn send(&mut self, msg: &Json) -> Result<(), String> {
        let line = dumps(msg)?;
        if line.len() > MAX_LINE_BYTES {
            return Err("message exceeds 4 MiB".into());
        }
        self.f.write_all(line.as_bytes()).map_err(|e| e.to_string())
    }
}

/// jsonl_channel.js `LineReader`: new complete lines since the last poll; lines that are not JSON, not v 1, of a type not allowed or of
/// another run are counted in `rejected` and skipped.
pub struct LineReader {
    file: PathBuf,
    run_id: String,
    allowed: Vec<String>,
    pos: u64,
    rest: Vec<u8>,
    pub rejected: u64,
}

impl LineReader {
    pub fn new(file: &Path, run_id: &str, allowed: &[&str]) -> LineReader {
        LineReader {
            file: file.to_path_buf(),
            run_id: run_id.to_string(),
            allowed: allowed.iter().map(|s| s.to_string()).collect(),
            pos: 0,
            rest: Vec::new(),
            rejected: 0,
        }
    }

    pub fn poll(&mut self) -> Vec<Json> {
        let Ok(meta) = std::fs::metadata(&self.file) else {
            return Vec::new();
        };
        let size = meta.len();
        if size <= self.pos {
            return Vec::new();
        }
        let mut chunk = vec![0u8; (size - self.pos) as usize];
        let read = File::open(&self.file).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.pos))?;
            f.read_exact(&mut chunk)
        });
        if read.is_err() {
            // JS: readSync throws out of poll; here the next poll tries again from the same place
            return Vec::new();
        }
        self.pos = size;
        let mut buf = std::mem::take(&mut self.rest);
        buf.extend_from_slice(&chunk);
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else {
            self.rest = buf;
            return Vec::new();
        };
        self.rest = buf[end + 1..].to_vec();
        let text = String::from_utf8_lossy(&buf[..end]).into_owned();
        let mut out = Vec::new();
        for line in text.split('\n') {
            if line.is_empty() {
                continue;
            }
            match Json::parse(line) {
                Ok(m)
                    if m.get("v").num() == Some(1.0)
                        && m.get("type")
                            .str()
                            .is_some_and(|t| self.allowed.iter().any(|a| a == t))
                        && m.get("run_id").str() == Some(self.run_id.as_str()) =>
                {
                    out.push(m)
                }
                _ => self.rejected += 1,
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/test_rl_env_pure.js 'jsonl channel: one message per line, partial lines wait, invalid lines are counted, NaN refused'
    #[test]
    fn channel() {
        let dir = std::env::temp_dir().join(format!("rlch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("x.jsonl");
        let _ = std::fs::remove_file(&file);
        let mut w = LineWriter::open(&file).expect("w");
        let mut r = LineReader::new(&file, "r", &["obs", "act"]);
        assert!(r.poll().is_empty());
        w.send(&Json::parse(r#"{"v":1,"type":"obs","run_id":"r","seq":0}"#).expect("j"))
            .expect("send");
        let mut f = OpenOptions::new().append(true).open(&file).expect("f");
        f.write_all(br#"{"v":1,"type":"obs","run_id":"r","se"#)
            .expect("w");
        assert_eq!(r.poll().len(), 1);
        f.write_all(b"q\":1}\nnot json\n{\"v\":1,\"type\":\"bye\",\"run_id\":\"r\"}\n{\"v\":1,\"type\":\"act\",\"run_id\":\"other\"}\n").expect("w");
        let got: Vec<f64> = r
            .poll()
            .iter()
            .map(|m| m.get("seq").num().unwrap_or(-1.0))
            .collect();
        assert_eq!(got, [1.0]);
        assert_eq!(r.rejected, 3);
        assert!(dumps(&Json::parse(r#"{"reward":1}"#).expect("j")).is_ok());
        assert_eq!(
            dumps(&js::obj(vec![("reward", js::num(f64::NAN))])).unwrap_err(),
            "non-finite number in message"
        );
        assert!(dumps(&js::obj(vec![("reward", js::num(f64::INFINITY))])).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
