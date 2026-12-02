//! The Syncmatica server side (0.3.20) of the simulator's packet front end: the Rust port of scripts/sim/front/syncmatica.js (the server-wide
//! list of Litematica placements and their files over the mod's channel `syncmatica:main`), with the wire format of net::syncmatica (the bots'
//! client). Kept in the front end: it is protocol framing and a file store, no game state. The exchange (the mod's ServerCommunicationManager):
//!   join                -> register_version (server version)    client register_version -> feature_request    client feature -> feature, confirm_user (the list)
//!   register_metadata   -> request_download (a file this server already has, by hash: listed at once); send_litematic -> received_litematic per chunk;
//!                          finished_litematic: hash checked, the placement listed, register_metadata to every confirmed player (cancel_share on a bad hash)
//!   request_download    -> send_litematic (16384 a packet), the next after each received_litematic, finished_litematic after the last (cancel_litematic: no file)
//!   remove_syncmatic    -> the placement removed, remove_syncmatic to everyone
//! Every payload a player sends is untrusted: a bad one is logged once and dropped; an upload is capped at 32 MiB.

use crate::net::syncmatica::{
    decode, encode, hash_of, read_metadata, write_metadata, Placement, Reader, Writer, CHUNK,
    FEATURES, MAX_FILE, VERSION,
};
use std::collections::HashMap;
use std::sync::Arc;

struct Up {
    p: Placement,
    data: Vec<u8>,
}
struct Down {
    file: Arc<Vec<u8>>,
    offset: usize,
}
struct User {
    features: Vec<&'static str>,
    ready: bool,
    up: HashMap<String, Up>,
    down: HashMap<String, Down>,
}

/// The server's state: the placements in listing order, the files by hash, the players in joining order.
#[derive(Default)]
pub struct SyncServer {
    list: Vec<Placement>,
    files: HashMap<String, Arc<Vec<u8>>>,
    users: Vec<(String, User)>,
    /// (player, payload) to send, in order
    pub out: Vec<(String, Vec<u8>)>,
    /// the last errors (logged by the front end)
    pub errors: Vec<String>,
}

fn uuid(id: &str) -> Vec<u8> {
    Writer::default().uuid(Some(id)).done()
}

impl SyncServer {
    fn send(&mut self, to: &str, ty: &str, body: &[u8]) {
        match encode(ty, body) {
            Ok(b) => self.out.push((to.to_string(), b)),
            Err(e) => self.errors.push(e),
        }
    }
    fn user(&mut self, name: &str) -> Option<&mut User> {
        self.users
            .iter_mut()
            .find(|u| u.0 == name)
            .map(|u| &mut u.1)
    }

    /// A player joined: the server's version.
    pub fn join(&mut self, name: &str) {
        self.users.retain(|u| u.0 != name);
        self.users.push((
            name.to_string(),
            User {
                features: FEATURES.to_vec(),
                ready: false,
                up: HashMap::new(),
                down: HashMap::new(),
            },
        ));
        let v = Writer::default().utf(VERSION).done();
        self.send(name, "register_version", &v);
    }
    pub fn leave(&mut self, name: &str) {
        self.users.retain(|u| u.0 != name);
    }

    /// One payload from a player.
    pub fn receive(&mut self, name: &str, buf: &[u8]) {
        if self.user(name).is_none() {
            return;
        }
        let (ty, body) = match decode(buf) {
            Ok((Some(t), _, b)) => (t, b.to_vec()),
            Ok((None, _, _)) => return,
            Err(_) => {
                self.errors
                    .push(format!("syncmatica: undecodable payload from {name}"));
                return;
            }
        };
        if let Err(e) = self.handle(name, ty, &body) {
            self.errors
                .push(format!("syncmatica {ty} from {name}: {e}"));
        }
    }

    fn handle(&mut self, name: &str, ty: &str, body: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(body);
        match ty {
            "register_version" => {
                r.utf(64)?;
                self.send(name, "feature_request", &[]);
            }
            "feature_request" => {
                let b = Writer::default().utf(&FEATURES.join("\n")).done();
                self.send(name, "feature", &b);
            }
            "feature" => {
                let theirs = r.utf(32767)?;
                let theirs: Vec<&str> = theirs.split('\n').filter(|s| !s.is_empty()).collect();
                let feats: Vec<&'static str> = FEATURES
                    .iter()
                    .copied()
                    .filter(|f| theirs.contains(f))
                    .collect();
                let b = Writer::default().utf(&FEATURES.join("\n")).done();
                self.send(name, "feature", &b);
                let mut list = Writer::default().int(self.list.len() as i32).done();
                for p in &self.list {
                    list.extend(write_metadata(p, &feats));
                }
                if let Some(u) = self.user(name) {
                    u.features = feats;
                    u.ready = true;
                }
                self.send(name, "confirm_user", &list);
            }
            "register_metadata" => {
                let feats = self
                    .user(name)
                    .map(|u| u.features.clone())
                    .unwrap_or_default();
                let p = read_metadata(&mut r, &feats)?;
                if self.files.contains_key(&p.hash) {
                    self.publish(p);
                } else {
                    let id = p.id.clone();
                    if let Some(u) = self.user(name) {
                        u.up.insert(
                            id.clone(),
                            Up {
                                p,
                                data: Vec::new(),
                            },
                        );
                    }
                    self.send(name, "request_download", &uuid(&id));
                }
            }
            "send_litematic" => {
                let id = r.uuid()?;
                let n = r.int()?;
                let left = r.left() as i64;
                let ok = {
                    let Some(u) = self.user(name) else {
                        return Ok(());
                    };
                    match u.up.get_mut(&id) {
                        Some(up) if n >= 0 && i64::from(n) <= left => {
                            let part = r.bytes(i64::from(n))?;
                            up.data.extend_from_slice(part);
                            if up.data.len() > MAX_FILE {
                                u.up.remove(&id);
                                false
                            } else {
                                true
                            }
                        }
                        _ => false,
                    }
                };
                let ty = if ok {
                    "received_litematic"
                } else {
                    "cancel_litematic"
                };
                self.send(name, ty, &uuid(&id));
            }
            "finished_litematic" => {
                let id = r.uuid()?;
                let Some(up) = self.user(name).and_then(|u| u.up.remove(&id)) else {
                    return Ok(());
                };
                if hash_of(&up.data) != up.p.hash {
                    self.send(name, "cancel_share", &uuid(&id));
                    return Ok(());
                }
                self.files.insert(up.p.hash.clone(), Arc::new(up.data));
                self.publish(up.p);
            }
            "request_download" => {
                let id = r.uuid()?;
                let file = self
                    .list
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(|p| self.files.get(&p.hash))
                    .cloned();
                let Some(file) = file else {
                    self.send(name, "cancel_litematic", &uuid(&id));
                    return Ok(());
                };
                if let Some(u) = self.user(name) {
                    u.down.insert(id.clone(), Down { file, offset: 0 });
                }
                self.chunk(name, &id);
            }
            "received_litematic" => {
                let id = r.uuid()?;
                self.chunk(name, &id);
            }
            "remove_syncmatic" => {
                let id = r.uuid()?;
                let before = self.list.len();
                self.list.retain(|p| p.id != id);
                if self.list.len() != before {
                    let ready: Vec<String> = self
                        .users
                        .iter()
                        .filter(|u| u.1.ready)
                        .map(|u| u.0.clone())
                        .collect();
                    for n in ready {
                        self.send(&n, "remove_syncmatic", &uuid(&id));
                    }
                }
            }
            _ => {} // modify requests, messages: nothing the bots send
        }
        Ok(())
    }

    /// The next chunk of a download, or its end.
    fn chunk(&mut self, name: &str, id: &str) {
        let next = {
            let Some(u) = self.user(name) else { return };
            let Some(d) = u.down.get_mut(id) else { return };
            if d.offset >= d.file.len() {
                u.down.remove(id);
                None
            } else {
                let end = (d.offset + CHUNK).min(d.file.len());
                let part = d.file[d.offset..end].to_vec();
                d.offset = end;
                Some(part)
            }
        };
        match next {
            None => self.send(name, "finished_litematic", &uuid(id)),
            Some(part) => {
                let b = Writer::default()
                    .uuid(Some(id))
                    .int(part.len() as i32)
                    .bytes(&part)
                    .done();
                self.send(name, "send_litematic", &b);
            }
        }
    }

    /// A placement into the list (a known id replaced in place) and to every confirmed player.
    fn publish(&mut self, p: Placement) {
        match self.list.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p.clone(),
            None => self.list.push(p.clone()),
        }
        let ready: Vec<(String, Vec<&'static str>)> = self
            .users
            .iter()
            .filter(|u| u.1.ready)
            .map(|u| (u.0.clone(), u.1.features.clone()))
            .collect();
        for (n, f) in ready {
            let b = write_metadata(&p, &f);
            self.send(&n, "register_metadata", &b);
        }
    }

    /// The placements listed (tests).
    pub fn placements(&self) -> usize {
        self.list.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::syncmatica::{Event, Syncmatica};

    /// A client (net::syncmatica, the bots' own) shares a file with this server, a second client lists and downloads it: the bytes and the
    /// placement arrive whole, a third file with a wrong hash is refused.
    #[test]
    fn share_list_and_download_through_the_server() {
        let mut srv = SyncServer::default();
        let mut a = Syncmatica::default();
        let mut b = Syncmatica::default();
        // payloads in flight until nobody has anything to say
        fn run(
            srv: &mut SyncServer,
            c: &mut [(&str, &mut Syncmatica)],
            first: Vec<(String, Vec<u8>)>,
        ) {
            let mut q: Vec<(String, Vec<u8>)> = first;
            for _ in 0..10000 {
                if q.is_empty() && srv.out.is_empty() {
                    break;
                }
                for (from, buf) in std::mem::take(&mut q) {
                    srv.receive(&from, &buf);
                }
                for (to, buf) in std::mem::take(&mut srv.out) {
                    if let Some((n, cl)) = c.iter_mut().find(|x| x.0 == to) {
                        let mut out = Vec::new();
                        cl.receive(&buf, &mut |o: &[u8]| out.push(o.to_vec()));
                        for o in out {
                            q.push((n.to_string(), o));
                        }
                    }
                }
            }
        }
        srv.join("A");
        srv.join("B");
        run(&mut srv, &mut [("A", &mut a), ("B", &mut b)], Vec::new());
        assert!(a.ready && b.ready);
        let file: Vec<u8> = (0..40000u32).map(|i| (i * 7 % 251) as u8).collect();
        let p = Placement {
            id: "0f0e0d0c-0b0a-4908-8706-050403020100".into(),
            file_name: "farm.litematic".into(),
            hash: hash_of(&file),
            pos: (10, 64, -3),
            dimension: "minecraft:overworld".into(),
            rotation: "CLOCKWISE_90".into(),
            mirror: "NONE".into(),
            owner: Some("2f0e0d0c-0b0a-4908-8706-050403020100".into()),
            owner_name: Some("A".into()),
            ..Placement::default()
        };
        let first = a.share(&p.id, file.clone(), p.clone()).expect("share");
        run(
            &mut srv,
            &mut [("A", &mut a), ("B", &mut b)],
            vec![("A".into(), first)],
        );
        assert_eq!(
            srv.placements(),
            1,
            "errors {:?} events {:?}",
            srv.errors,
            a.events
                .iter()
                .filter(|e| !matches!(e, Event::Ready(_)))
                .collect::<Vec<_>>()
        );
        let got = b
            .placements
            .get(&p.id)
            .cloned()
            .expect("B lists the placement");
        assert_eq!(
            (got.pos, got.rotation.as_str()),
            ((10, 64, -3), "CLOCKWISE_90")
        );
        let req = b.fetch(&p.id).expect("fetch").expect("a request");
        run(
            &mut srv,
            &mut [("A", &mut a), ("B", &mut b)],
            vec![("B".into(), req)],
        );
        let done = b.events.iter().any(
            |e| matches!(e, Event::Downloaded { id, file: data } if *id == p.id && *data == file),
        );
        assert!(done, "B downloaded the file whole: {:?}", b.events.len());
        // the same file under a new id: the server has it by hash, so it is listed at once (no upload asked for)
        let mut again = p.clone();
        again.id = "1f0e0d0c-0b0a-4908-8706-050403020100".into();
        let first = a.share(&again.id, file, again.clone()).expect("share");
        srv.receive("A", &first);
        assert_eq!(srv.placements(), 2);
        assert!(srv.out.iter().all(|(to, buf)| {
            let ty = decode(buf).ok().and_then(|d| d.0);
            ty == Some("register_metadata") && (to == "A" || to == "B")
        }));
        // an upload whose bytes do not match its hash is refused (cancel_share) and not listed
        srv.out.clear();
        let mut w = Writer::default();
        let mut bad = p.clone();
        bad.id = "3f0e0d0c-0b0a-4908-8706-050403020100".into();
        bad.hash = hash_of(b"other bytes");
        srv.receive(
            "A",
            &encode("register_metadata", &write_metadata(&bad, &FEATURES)).expect("enc"),
        );
        let body = w.uuid(Some(&bad.id)).int(3).bytes(b"abc").done();
        srv.receive("A", &encode("send_litematic", &body).expect("enc"));
        srv.receive(
            "A",
            &encode(
                "finished_litematic",
                &Writer::default().uuid(Some(&bad.id)).done(),
            )
            .expect("enc"),
        );
        assert_eq!(srv.placements(), 2);
        let last = srv
            .out
            .last()
            .and_then(|o| decode(&o.1).ok().and_then(|d| d.0));
        assert_eq!(last, Some("cancel_share"));
    }
}
