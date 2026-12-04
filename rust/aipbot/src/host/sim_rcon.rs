//! RCON for the simulated server (docs/proposed/bot-rust/sim.md): the JS harness grades from the server over RCON (src/rl/rcon.js); on
//! the simulator the commands go to serve (front.js answers them in-process; here the harness is another process). Vanilla's RconClient
//! protocol: an auth packet (type 3) answered with type 2 and the request id (-1 when the password is wrong), commands (type 2) answered
//! with type 0 in parts of at most 4096 characters, any other type answered "Unknown request <hex>" (rcon.js's end-of-reply marker).
//!
//! Only on a loopback address (the test container has no network), only with a password, at most 4 clients, requests of at most 1446
//! bytes (vanilla's limit); a malformed packet closes that client. The commands run on the simulation thread between ticks
//! ([`start`]'s channel); a client waits at most 60 s for its answer. A connection has no idle limit (vanilla's RconClient: `setSoTimeout(0)`):
//! the harness opens one at its start and may leave it idle for the whole build (TASK-090: a 600 s read timeout here closed it after ~45 game
//! minutes at SIM_SPEED 20, and the judge's `forceload add`, written to the closed socket, was never answered).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

/// What the simulation thread is handed between ticks: an RCON command with the channel for its answer, or a wake-up (the harness granted game
/// time: a pacing wait ends early, harness-clock.md section 5).
pub enum SimReq {
    Rcon(String, Sender<String>),
    Wake,
}

/// Largest request body vanilla reads (RconClient: 1460-byte buffer less the header).
pub const MAX_REQUEST: usize = 1446;
const MAX_CLIENTS: usize = 4;

/// Binds `addr` (loopback only) and serves RCON on a thread; every command goes to `to_sim` with a channel for its answer.
pub fn start(addr: &str, password: &str, to_sim: Sender<SimReq>) -> Result<SocketAddr, String> {
    let a: SocketAddr = addr
        .parse()
        .map_err(|_| format!("--rcon {addr}: ip:port"))?;
    if !a.ip().is_loopback() {
        return Err(format!("--rcon {addr}: loopback addresses only"));
    }
    if password.is_empty() {
        return Err("RCON needs a password (RCON_PASSWORD)".into());
    }
    let l = TcpListener::bind(a).map_err(|e| format!("rcon {addr}: {e}"))?;
    let bound = l.local_addr().map_err(|e| e.to_string())?;
    let pw = password.to_string();
    let live = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("rcon".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                if live.load(Ordering::SeqCst) >= MAX_CLIENTS {
                    continue;
                }
                live.fetch_add(1, Ordering::SeqCst);
                let (pw, tx, live) = (pw.clone(), to_sim.clone(), live.clone());
                let ok = std::thread::Builder::new()
                    .name("rcon-client".into())
                    .spawn(move || {
                        let _ = client(s, &pw, &tx);
                        live.fetch_sub(1, Ordering::SeqCst);
                    });
                if ok.is_err() {
                    eprintln!("[rcon] no thread for a client");
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(bound)
}

/// One packet: length, id, type, body, two zero bytes.
pub fn encode(id: i32, kind: i32, body: &str) -> Vec<u8> {
    let b = body.as_bytes();
    let mut o = Vec::with_capacity(14 + b.len());
    o.extend_from_slice(&(10 + b.len() as i32).to_le_bytes());
    o.extend_from_slice(&id.to_le_bytes());
    o.extend_from_slice(&kind.to_le_bytes());
    o.extend_from_slice(b);
    o.extend_from_slice(&[0, 0]);
    o
}

fn read_i32(s: &mut TcpStream) -> std::io::Result<i32> {
    let mut b = [0u8; 4];
    s.read_exact(&mut b)?;
    Ok(i32::from_le_bytes(b))
}

fn client(mut s: TcpStream, password: &str, to_sim: &Sender<SimReq>) -> std::io::Result<()> {
    // no read timeout, as vanilla (RconClient: setSoTimeout(0)); the client ends when the harness closes the connection
    s.set_read_timeout(None)?;
    let mut authed = false;
    loop {
        let len = read_i32(&mut s)?;
        if !(10..=(MAX_REQUEST as i32 + 10)).contains(&len) {
            return Ok(());
        }
        let id = read_i32(&mut s)?;
        let kind = read_i32(&mut s)?;
        let mut body = vec![0u8; len as usize - 8];
        s.read_exact(&mut body)?;
        let text = String::from_utf8_lossy(&body[..body.len() - 2]).to_string();
        match kind {
            3 => {
                authed = text == password;
                s.write_all(&encode(if authed { id } else { -1 }, 2, ""))?;
            }
            2 if authed => {
                let (tx, rx) = channel();
                if to_sim.send(SimReq::Rcon(text, tx)).is_err() {
                    return Ok(());
                }
                let out = rx.recv_timeout(Duration::from_secs(60)).unwrap_or_default();
                let chars: Vec<char> = out.chars().collect();
                if chars.is_empty() {
                    s.write_all(&encode(id, 0, ""))?;
                }
                for part in chars.chunks(4096) {
                    s.write_all(&encode(id, 0, &part.iter().collect::<String>()))?;
                }
            }
            _ if authed => s.write_all(&encode(id, 0, &format!("Unknown request {kind:x}")))?,
            _ => s.write_all(&encode(-1, 2, ""))?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &mut TcpStream) -> (i32, i32, String) {
        let len = read_i32(s).unwrap();
        let id = read_i32(s).unwrap();
        let kind = read_i32(s).unwrap();
        let mut b = vec![0u8; len as usize - 8];
        s.read_exact(&mut b).unwrap();
        (
            id,
            kind,
            String::from_utf8(b[..b.len() - 2].to_vec()).unwrap(),
        )
    }

    /// Auth (wrong, then right), a command answered by the simulation thread, a long answer in 4096-character parts, the marker.
    #[test]
    fn auth_commands_and_parts() {
        let (tx, rx) = channel::<SimReq>();
        assert!(start("0.0.0.0:0", "pw", tx.clone()).is_err());
        assert!(start("127.0.0.1:0", "", tx.clone()).is_err());
        let a = start("127.0.0.1:0", "pw", tx).unwrap();
        std::thread::spawn(move || {
            while let Ok(r) = rx.recv() {
                let SimReq::Rcon(line, ans) = r else { continue };
                let _ = ans.send(if line == "long" {
                    "x".repeat(5000)
                } else {
                    format!("did {line}")
                });
            }
        });
        let mut s = TcpStream::connect(a).unwrap();
        s.write_all(&encode(1, 2, "list")).unwrap();
        assert_eq!(read(&mut s).0, -1);
        s.write_all(&encode(2, 3, "nope")).unwrap();
        assert_eq!(read(&mut s), (-1, 2, String::new()));
        s.write_all(&encode(3, 3, "pw")).unwrap();
        assert_eq!(read(&mut s), (3, 2, String::new()));
        s.write_all(&encode(4, 2, "tp a 1 2 3")).unwrap();
        assert_eq!(read(&mut s), (4, 0, "did tp a 1 2 3".into()));
        s.write_all(&encode(5, 2, "long")).unwrap();
        let (p1, p2) = (read(&mut s), read(&mut s));
        assert_eq!((p1.2.len(), p2.2.len()), (4096, 904));
        s.write_all(&encode(6, 0, "")).unwrap();
        assert_eq!(read(&mut s), (6, 0, "Unknown request 0".into()));
        // a request over the limit closes the client
        let mut big = encode(7, 2, &"y".repeat(MAX_REQUEST + 1));
        s.write_all(&big).unwrap();
        big.clear();
        let mut b = [0u8; 1];
        assert_eq!(s.read(&mut b).unwrap_or(0), 0);
    }
}
