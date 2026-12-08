//! src/rl/rcon.js: the Source RCON client the harness (never the bot) resets episodes with. A command's reply may span several packets of at
//! most 4096 bytes: a part shorter than that ends it; after a full part a second request of an unknown type (the marker) is sent on its own
//! and the server's "Unknown request 0" answer to it ends the reply. A command with parts but no end by the timeout resolves to what came.
//! (host::rcon is the minimal one-packet client of the live checks; this one is the env's and could replace it.)

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const TYPE_AUTH: i32 = 3;
pub const TYPE_EXEC: i32 = 2;
pub const MAX_BODY: usize = 4096;

/// rcon.js `encode(id, type, body)`.
pub fn encode(id: i32, ty: i32, body: &str) -> Vec<u8> {
    let b = body.as_bytes();
    let mut out = Vec::with_capacity(14 + b.len());
    out.extend_from_slice(&((10 + b.len()) as i32).to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&ty.to_le_bytes());
    out.extend_from_slice(b);
    out.extend_from_slice(&[0, 0]);
    out
}

/// One packet (id, type, body).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pkt {
    pub id: i32,
    pub ty: i32,
    pub body: String,
}

/// rcon.js `decode(buf)`: the whole packets in a byte stream and the rest.
pub fn decode(buf: &[u8]) -> Result<(Vec<Pkt>, Vec<u8>), String> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while buf.len() - off >= 4 {
        let len = i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        if len < 10 || len as i64 > (MAX_BODY + 10) as i64 {
            return Err(format!("rcon: bad packet length {len}"));
        }
        let len = len as usize;
        if buf.len() - off < 4 + len {
            break;
        }
        let id = i32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
        let ty = i32::from_le_bytes([buf[off + 8], buf[off + 9], buf[off + 10], buf[off + 11]]);
        let body = String::from_utf8_lossy(&buf[off + 12..off + 4 + len - 2]).into_owned();
        out.push(Pkt { id, ty, body });
        off += 4 + len;
    }
    Ok((out, buf[off..].to_vec()))
}

/// `body.length` in UTF-16 code units (the JS string length the 4096 test reads).
fn js_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

pub struct Rcon {
    s: TcpStream,
    next_id: i32,
    rest: Vec<u8>,
    pub timeout_ms: u64,
}

impl Rcon {
    /// rcon.js `connect()` (authentication; "rcon: authentication failed").
    pub fn connect(host: &str, port: u16, password: &str, timeout_ms: u64) -> Result<Rcon, String> {
        let s = TcpStream::connect((host, port)).map_err(|e| e.to_string())?;
        let _ = s.set_nodelay(true);
        let mut r = Rcon {
            s,
            next_id: 1,
            rest: Vec::new(),
            timeout_ms,
        };
        let id = r.next_id;
        r.next_id += 1;
        r.write(&encode(id, TYPE_AUTH, password))?;
        // wall: TCP read deadline of the RCON client (I/O guard, not game time)
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let p = r
                .read_packet(deadline)?
                .ok_or(format!("rcon: timeout after {timeout_ms} ms"))?;
            if p.id == -1 {
                return Err("rcon: authentication failed".into());
            }
            // the server answers an auth request with an empty type-0 packet first, then the type-2 result
            if p.id == id && p.ty == TYPE_EXEC {
                return Ok(r);
            }
        }
    }

    fn write(&mut self, b: &[u8]) -> Result<(), String> {
        self.s.write_all(b).map_err(|e| e.to_string())
    }

    /// The next packet, or None at the deadline.
    fn read_packet(&mut self, deadline: Instant) -> Result<Option<Pkt>, String> {
        loop {
            let (mut ps, rest) = decode(&self.rest)?;
            if !ps.is_empty() {
                let p = ps.remove(0);
                // put back what follows the first packet
                let mut b = Vec::new();
                for q in &ps {
                    b.extend_from_slice(&encode(q.id, q.ty, &q.body));
                }
                b.extend_from_slice(&rest);
                self.rest = b;
                return Ok(Some(p));
            }
            // wall: TCP read deadline of the RCON client (I/O guard, not game time)
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            let _ = self
                .s
                .set_read_timeout(Some((deadline - now).max(Duration::from_millis(1))));
            let mut buf = [0u8; 8192];
            match self.s.read(&mut buf) {
                Ok(0) => return Err("rcon: connection closed".into()),
                Ok(n) => self.rest.extend_from_slice(&buf[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None)
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// rcon.js `command(cmd)`: the command's whole text output.
    pub fn command(&mut self, cmd: &str) -> Result<String, String> {
        let (id, marker) = (self.next_id, self.next_id + 1);
        self.next_id += 2;
        self.write(&encode(id, TYPE_EXEC, cmd))?;
        // wall: TCP read deadline of the RCON client (I/O guard, not game time)
        let deadline = Instant::now() + Duration::from_millis(self.timeout_ms);
        let mut parts: Vec<String> = Vec::new();
        let mut marker_sent = false;
        loop {
            let Some(p) = self.read_packet(deadline)? else {
                // a server that ignores the marker: what arrived by the timeout is the reply
                return if parts.is_empty() {
                    Err(format!("rcon: timeout after {} ms", self.timeout_ms))
                } else {
                    Ok(parts.concat())
                };
            };
            if p.id == id {
                let short = js_len(&p.body) < 4096;
                parts.push(p.body);
                if short {
                    if !marker_sent {
                        return Ok(parts.concat());
                    }
                } else if !marker_sent {
                    marker_sent = true;
                    self.write(&encode(marker, 0, ""))?;
                }
            } else if p.id == marker && marker_sent {
                return Ok(parts.concat());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/test_rl_env_pure.js 'rcon packets round-trip and split a byte stream'
    #[test]
    fn packets_round_trip() {
        let a = encode(7, 2, "list");
        let b = encode(8, 0, "There are 0 players");
        let mut buf = a.clone();
        buf.extend_from_slice(&b);
        buf.extend_from_slice(&b[..5]);
        let (pk, rest) = decode(&buf).expect("decode");
        assert_eq!(
            pk.iter()
                .map(|p| (p.id, p.ty, p.body.as_str()))
                .collect::<Vec<_>>(),
            [(7, 2, "list"), (8, 0, "There are 0 players")]
        );
        assert_eq!(rest.len(), 5);
        assert_eq!(
            decode(&[255, 255, 255, 127, 0, 0, 0, 0]).unwrap_err(),
            "rcon: bad packet length 2147483647"
        );
    }
}
