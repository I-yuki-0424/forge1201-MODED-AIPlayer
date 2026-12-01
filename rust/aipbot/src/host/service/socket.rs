//! The control socket: a unix socket (mode 0600) and nothing else. Each client gets a reader thread (lines up to `proto::MAX_LINE`, a
//! longer line closes the connection) and a writer thread fed by a bounded queue (a client that does not read is dropped, it never
//! blocks the host). At most [`MAX_CLIENTS`] at once.

use super::proto;
use super::Service;
use std::io::{Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::Duration;

pub const MAX_CLIENTS: usize = 4;
/// Lines queued for one client before it counts as gone.
pub const QUEUE: usize = 4096;

/// A client's outgoing side.
pub struct Out {
    tx: SyncSender<String>,
    open: Arc<AtomicBool>,
}

impl Out {
    pub fn alive(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
    /// Queues a line; false (and the client is closed) when it is gone or its queue is full.
    pub fn send(&self, line: &str) -> bool {
        if !self.alive() {
            return false;
        }
        match self.tx.try_send(line.to_string()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.open.store(false, Ordering::SeqCst);
                false
            }
        }
    }
}

/// Binds the socket: an old socket file at the path is replaced, anything else there is an error; the file is made 0600.
pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    if let Ok(m) = std::fs::symlink_metadata(path) {
        if m.file_type().is_socket() {
            std::fs::remove_file(path)?;
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "a file that is not a socket is in the way",
            ));
        }
    }
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

/// The accept loop (its own thread).
pub fn accept(l: UnixListener, svc: Arc<Service>) {
    for s in l.incoming() {
        let Ok(mut s) = s else { continue };
        if svc.clients() >= MAX_CLIENTS {
            let e = proto::Error::new("unavailable", "too many clients");
            let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
            let _ = writeln!(s, "{}", proto::refuse(0, &e));
            continue;
        }
        let _ = client(s, svc.clone());
    }
}

fn client(s: UnixStream, svc: Arc<Service>) -> std::io::Result<()> {
    let w = s.try_clone()?;
    w.set_write_timeout(Some(Duration::from_secs(5)))?;
    let (tx, rx) = sync_channel::<String>(QUEUE);
    let open = Arc::new(AtomicBool::new(true));
    let out = Out {
        tx: tx.clone(),
        open: open.clone(),
    };
    let me = Out {
        tx,
        open: open.clone(),
    };
    let o2 = open.clone();
    std::thread::Builder::new()
        .name("client-w".into())
        .spawn(move || writer(w, rx, o2))?;
    svc.add_client(out);
    std::thread::Builder::new()
        .name("client-r".into())
        .spawn(move || reader(s, svc, me, open))?;
    Ok(())
}

fn writer(mut w: UnixStream, rx: Receiver<String>, open: Arc<AtomicBool>) {
    use std::sync::mpsc::RecvTimeoutError;
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(mut line) => {
                line.push('\n');
                if w.write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
            // the reader ended and everything queued is written
            Err(RecvTimeoutError::Timeout) if !open.load(Ordering::SeqCst) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    open.store(false, Ordering::SeqCst);
    let _ = w.shutdown(std::net::Shutdown::Both);
}

/// Splits the stream into lines (bytes; a line that is not UTF-8 is a bad request) and answers each.
fn reader(mut s: UnixStream, svc: Arc<Service>, out: Out, open: Arc<AtomicBool>) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    'conn: while open.load(Ordering::SeqCst) {
        let n = match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(p) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=p).collect();
            let line = &line[..line.len() - 1];
            if line.len() > proto::MAX_LINE {
                out.send(&proto::refuse(
                    0,
                    &proto::Error::new("bad_request", "line too long: closing"),
                ));
                break 'conn;
            }
            let reply = match std::str::from_utf8(line) {
                Ok(t) => answer(&svc, t.trim_end_matches('\r')),
                Err(_) => proto::refuse(0, &proto::Error::new("bad_request", "not UTF-8")),
            };
            if !out.send(&reply) {
                break 'conn;
            }
        }
        if buf.len() > proto::MAX_LINE {
            out.send(&proto::refuse(
                0,
                &proto::Error::new("bad_request", "line too long: closing"),
            ));
            break;
        }
    }
    // the writer drains what is queued, then closes
    drop(out);
    open.store(false, Ordering::SeqCst);
}

/// One request line -> its answer line.
pub fn answer(svc: &Arc<Service>, line: &str) -> String {
    if line.trim().is_empty() {
        return proto::refuse(0, &proto::Error::new("bad_request", "empty line"));
    }
    match proto::parse(line) {
        Err((id, e)) => proto::refuse(id, &e),
        Ok(r) => match svc.handle(r.m) {
            Ok(v) => proto::answer(r.id, v),
            Err(e) => proto::refuse(r.id, &e),
        },
    }
}
