//! A minimal RCON client (the Source RCON protocol Minecraft speaks): what the live checks use to ask the SERVER about a bot's effects
//! (`data get entity`, `execute if block`, `tick query`), never the bot's own state. The password comes from the caller (an environment
//! variable of the run); it is never printed.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub struct Rcon {
    s: TcpStream,
    id: i32,
}

const LOGIN: i32 = 3;
const COMMAND: i32 = 2;
/// The largest reply body accepted (the server's own limit is 4096 per packet).
const MAX_BODY: usize = 1 << 16;

impl Rcon {
    pub fn connect(addr: &str, password: &str) -> io::Result<Rcon> {
        let s = TcpStream::connect(addr)?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut r = Rcon { s, id: 0 };
        let (id, _) = r.request(LOGIN, password)?;
        if id == -1 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "rcon: login refused",
            ));
        }
        Ok(r)
    }

    fn request(&mut self, kind: i32, body: &str) -> io::Result<(i32, String)> {
        self.id = self.id.wrapping_add(1).max(1);
        let mut p = Vec::with_capacity(14 + body.len());
        p.extend_from_slice(&((10 + body.len()) as i32).to_le_bytes());
        p.extend_from_slice(&self.id.to_le_bytes());
        p.extend_from_slice(&kind.to_le_bytes());
        p.extend_from_slice(body.as_bytes());
        p.extend_from_slice(&[0, 0]);
        self.s.write_all(&p)?;
        let mut len = [0u8; 4];
        self.s.read_exact(&mut len)?;
        let n = i32::from_le_bytes(len);
        let n = usize::try_from(n)
            .ok()
            .filter(|&n| (10..=MAX_BODY).contains(&n))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "rcon: bad length"))?;
        let mut b = vec![0u8; n];
        self.s.read_exact(&mut b)?;
        let id = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let text = String::from_utf8_lossy(&b[8..n - 2]).into_owned();
        Ok((id, text))
    }

    /// One command; the server's answer text.
    pub fn cmd(&mut self, c: &str) -> io::Result<String> {
        self.request(COMMAND, c).map(|x| x.1)
    }
}

/// The numbers of a `data get entity <name> <path>` answer for a list of doubles or floats ("... [1.5d, 64.0d, -2.5d]").
pub fn numbers(answer: &str) -> Vec<f64> {
    let Some(a) = answer.find('[') else {
        return Vec::new();
    };
    let Some(b) = answer[a..].find(']') else {
        return Vec::new();
    };
    answer[a + 1..a + b]
        .split(',')
        .filter_map(|x| x.trim().trim_end_matches(['d', 'f', 'D', 'F']).parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_data_get_lists() {
        assert_eq!(
            numbers("Bot has the following entity data: [1.5d, 64.0d, -2.5d]"),
            vec![1.5, 64.0, -2.5]
        );
        assert_eq!(
            numbers("Bot has the following entity data: [90.0f, -0.5f]"),
            vec![90.0, -0.5]
        );
        assert!(numbers("No entity was found").is_empty());
    }
}
