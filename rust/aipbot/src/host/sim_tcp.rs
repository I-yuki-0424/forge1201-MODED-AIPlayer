//! The simulator's TCP game port (`aipbot sim serve` with `SIM_GAME_PORT=127.0.0.1:<port>`): a real Minecraft client (place_c's own
//! mineflayer bot that shares the blueprint through Syncmatica) connects to the in-process front end. Each connection is bridged onto an
//! in-memory connection of the front end's listener ([`crate::net::mem::external`]): the client's whole frames go in, the server's frames
//! come out. The front end never compresses, so the frames are plain length-prefixed packets both ways.
//!
//! Loopback only (the address must be 127.0.0.1 / ::1: the test container's own port, never published). A frame longer than 2 MiB or a
//! bad length ends that connection.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

/// The largest client frame the bridge passes on.
pub const MAX_FRAME: usize = 2 * 1024 * 1024;

/// The end of the last whole frame in `b` (0: none yet); Err on a bad length.
pub fn whole_frames(b: &[u8]) -> Result<usize, String> {
    let mut i = 0;
    loop {
        let (mut len, mut k) = (0usize, 0usize);
        loop {
            let Some(&c) = b.get(i + k) else {
                return Ok(i);
            };
            len |= ((c & 0x7f) as usize) << (7 * k);
            k += 1;
            if c & 0x80 == 0 {
                break;
            }
            if k == 3 {
                return Err("frame length longer than 3 bytes".into());
            }
        }
        if len > MAX_FRAME {
            return Err(format!("frame of {len} bytes"));
        }
        if i + k + len > b.len() {
            return Ok(i);
        }
        i += k + len;
    }
}

/// Starts the game port on `bind` (loopback only) for the front end listening on `mem_addr`.
pub fn start(bind: &str, mem_addr: &str) -> Result<(), String> {
    let a: SocketAddr = bind
        .parse()
        .map_err(|_| format!("SIM_GAME_PORT {bind}: host:port"))?;
    if !a.ip().is_loopback() {
        return Err(format!("SIM_GAME_PORT {bind}: loopback addresses only"));
    }
    let l = TcpListener::bind(a).map_err(|e| format!("SIM_GAME_PORT {bind}: {e}"))?;
    let mem_addr = mem_addr.to_string();
    std::thread::Builder::new()
        .name("sim-game-port".into())
        .spawn(move || {
            for (n, s) in l.incoming().enumerate() {
                let Ok(s) = s else { continue };
                let m = mem_addr.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("sim-tcp-{n}"))
                    .spawn(move || bridge(s, &m, n));
            }
        })
        .map_err(|e| format!("game port thread: {e}"))?;
    Ok(())
}

fn bridge(mut s: TcpStream, mem_addr: &str, n: usize) {
    let Ok(ext) = crate::net::mem::external(mem_addr, &format!("tcp{n}")) else {
        return;
    };
    let _ = s.set_nodelay(true);
    if s.set_read_timeout(Some(Duration::from_millis(2))).is_err() {
        ext.close();
        return;
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = vec![0u8; 64 * 1024];
    loop {
        match s.read(&mut tmp) {
            Ok(0) => break,
            Ok(k) => buf.extend_from_slice(&tmp[..k]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        match whole_frames(&buf) {
            Ok(0) => {}
            Ok(cut) => {
                if ext.write(&buf[..cut]).is_err() {
                    break;
                }
                buf.drain(..cut);
            }
            Err(e) => {
                eprintln!("[sim] game port connection {n}: {e}");
                break;
            }
        }
        let out = ext.take();
        if !out.is_empty() && s.write_all(&out).is_err() {
            break;
        }
        if ext.server_closed() {
            break;
        }
    }
    ext.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_frames_split_and_refuse() {
        assert_eq!(whole_frames(&[]), Ok(0));
        assert_eq!(whole_frames(&[2, 1]), Ok(0));
        assert_eq!(whole_frames(&[2, 1, 2]), Ok(3));
        assert_eq!(whole_frames(&[2, 1, 2, 1, 9, 3]), Ok(5));
        assert_eq!(whole_frames(&[0x80, 0x01]), Ok(0));
        assert!(whole_frames(&[0xff, 0xff, 0xff, 0x01]).is_err());
    }
}
