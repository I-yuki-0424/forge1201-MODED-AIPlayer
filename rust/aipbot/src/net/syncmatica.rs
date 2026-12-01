//! Port of src/transport/syncmatica.js: the Syncmatica client (Fabric): the server-wide list of Litematica placements and their files over the
//! mod's plugin channel `syncmatica:main`. The codec and the packet-driven state machine are here (`Syncmatica`, a `net::Channel`); what JS does
//! with timers and promises (the 60 s download timeout, the 6 s "the server had the file already" wait of a share) is the caller's: it calls
//! `expire_download` / `upload_idle` at those times and reads the outcome from the events. Wire format: syncmatica.js's header comment.

use super::{Channel, State};
use std::collections::{HashMap, VecDeque};

pub const CHANNEL: &str = "syncmatica:main";
pub const VERSION: &str = "0.3.20";
pub const FEATURES: [&str; 6] = [
    "CORE",
    "FEATURE",
    "MESSAGE",
    "CORE_EX",
    "VERSION",
    "DISPLAY_NAME",
];
pub const CHUNK: usize = 16384;
pub const ROTATIONS: [&str; 4] = [
    "NONE",
    "CLOCKWISE_90",
    "CLOCKWISE_180",
    "COUNTERCLOCKWISE_90",
];
pub const MIRRORS: [&str; 3] = ["NONE", "LEFT_RIGHT", "FRONT_BACK"];
pub const TYPES: [&str; 18] = [
    "register_metadata",
    "cancel_share",
    "request_download",
    "send_litematic",
    "received_litematic",
    "finished_litematic",
    "cancel_litematic",
    "remove_syncmatic",
    "register_version",
    "confirm_user",
    "feature_request",
    "feature",
    "modify",
    "modify_request",
    "modify_request_deny",
    "modify_request_accept",
    "modify_finish",
    "mesage",
];
pub const MAX_FILE: usize = 32 * 1024 * 1024;

pub type Res<T> = Result<T, String>;

// ---------------------------------------------------------------------------------------------------------------- codec

pub struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, i: 0 }
    }
    pub fn left(&self) -> usize {
        self.b.len() - self.i
    }
    fn need(&self, n: i64) -> Res<()> {
        if n < 0 || self.i as i64 + n > self.b.len() as i64 {
            return Err(format!(
                "syncmatica packet too short (need {n}, have {})",
                self.left()
            ));
        }
        Ok(())
    }
    pub fn int(&mut self) -> Res<i32> {
        self.need(4)?;
        let v = i32::from_be_bytes([
            self.b[self.i],
            self.b[self.i + 1],
            self.b[self.i + 2],
            self.b[self.i + 3],
        ]);
        self.i += 4;
        Ok(v)
    }
    pub fn long(&mut self) -> Res<i64> {
        self.need(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(&self.b[self.i..self.i + 8]);
        self.i += 8;
        Ok(i64::from_be_bytes(a))
    }
    pub fn varint(&mut self) -> Res<i32> {
        let (mut v, mut shift) = (0i32, 0u32);
        for _ in 0..5 {
            self.need(1)?;
            let c = self.b[self.i];
            self.i += 1;
            v |= ((c & 0x7f) as i32).wrapping_shl(shift);
            if c & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
        }
        Err("varint too long".into())
    }
    pub fn utf(&mut self, max: i64) -> Res<String> {
        let n = self.varint()? as i64;
        if n > max * 3 {
            return Err("string too long".into());
        }
        self.need(n)?;
        let s = String::from_utf8_lossy(&self.b[self.i..self.i + n as usize]).into_owned();
        self.i += n as usize;
        Ok(s)
    }
    pub fn uuid(&mut self) -> Res<String> {
        self.need(16)?;
        let s = uuid_str(&self.b[self.i..self.i + 16]);
        self.i += 16;
        Ok(s)
    }
    pub fn pos(&mut self) -> Res<(i32, i32, i32)> {
        Ok(unpack_pos(self.long()?))
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let r = &self.b[self.i..];
        self.i = self.b.len();
        r
    }
    pub fn bytes(&mut self, n: i64) -> Res<&'a [u8]> {
        self.need(n)?;
        let r = &self.b[self.i..self.i + n as usize];
        self.i += n as usize;
        Ok(r)
    }
}

fn uuid_str(b: &[u8]) -> String {
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// `Buffer.from(s, 'hex')` as Node decodes it: pairs of hex digits up to the first pair that is not one (an odd last digit is dropped).
fn node_hex(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let d = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i + 1 < b.len() {
        match (d(b[i]), d(b[i + 1])) {
            (Some(h), Some(l)) => out.push((h * 16 + l) as u8),
            _ => break,
        }
        i += 2;
    }
    out
}

#[derive(Default)]
pub struct Writer {
    pub out: Vec<u8>,
}
impl Writer {
    pub fn int(&mut self, v: i32) -> &mut Self {
        self.out.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn long(&mut self, v: i64) -> &mut Self {
        self.out.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn varint(&mut self, v: u32) -> &mut Self {
        let mut v = v;
        loop {
            let mut c = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                c |= 0x80;
            }
            self.out.push(c);
            if v == 0 {
                break;
            }
        }
        self
    }
    pub fn utf(&mut self, s: &str) -> &mut Self {
        self.varint(s.len() as u32);
        self.out.extend_from_slice(s.as_bytes());
        self
    }
    /// `uuid(u)`: the hex of the text without dashes (Node's decoding: a missing id writes nothing).
    pub fn uuid(&mut self, u: Option<&str>) -> &mut Self {
        let s = u.unwrap_or("undefined").replace('-', "");
        self.out.extend(node_hex(&s));
        self
    }
    pub fn pos(&mut self, p: (i32, i32, i32)) -> &mut Self {
        self.long(pack_pos(p))
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.out.extend_from_slice(b);
        self
    }
    pub fn done(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }
}

/// BlockPos long: x in the top 26 bits, z in the middle 26, y in the low 12 (signed).
pub fn unpack_pos(v: i64) -> (i32, i32, i32) {
    let x = (v >> 38) as i32;
    let z = ((v << 26) >> 38) as i32;
    let y = ((v << 52) >> 52) as i32;
    (x, y, z)
}
pub fn pack_pos((x, y, z): (i32, i32, i32)) -> i64 {
    (((x as i64) & 0x3ff_ffff) << 38) | (((z as i64) & 0x3ff_ffff) << 12) | ((y as i64) & 0xfff)
}

/// `encode(type, body)`: utf("syncmatica:<type>") + body.
pub fn encode(ty: &str, body: &[u8]) -> Res<Vec<u8>> {
    if !TYPES.contains(&ty) {
        return Err(format!("unknown syncmatica packet {ty}"));
    }
    let mut w = Writer::default();
    w.utf(&format!("syncmatica:{ty}")).bytes(body);
    Ok(w.done())
}

/// `decode(buf)`: (type when this client knows it, the sub-channel id, the body).
pub fn decode(buf: &[u8]) -> Res<(Option<&'static str>, String, &[u8])> {
    let mut r = Reader::new(buf);
    let id = r.utf(256)?;
    let ty = id
        .strip_prefix("syncmatica:")
        .filter(|t| !t.is_empty() && t.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'))
        .and_then(|t| TYPES.iter().find(|x| **x == t).copied());
    let body = r.rest();
    Ok((ty, id, body))
}

/// `hashOf(file)`: UUID.nameUUIDFromBytes(md5(file)).
pub fn hash_of(file: &[u8]) -> String {
    let mut d = super::md5::digest(&super::md5::digest(file));
    d[6] = (d[6] & 0x0f) | 0x30;
    d[8] = (d[8] & 0x3f) | 0x80;
    uuid_str(&d)
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubRegion {
    pub name: String,
    pub pos: (i32, i32, i32),
    pub rotation: String,
    pub mirror: String,
}

/// A placement (`readMetadata`): the absent fields of JS are None.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Placement {
    pub id: String,
    pub file_name: String,
    pub hash: String,
    pub name: Option<String>,
    pub owner: Option<String>,
    pub owner_name: Option<String>,
    pub last_modified_by: Option<String>,
    pub last_modified_name: Option<String>,
    pub litematic_version: Option<i32>,
    pub data_version: Option<i32>,
    pub pos: (i32, i32, i32),
    pub dimension: String,
    pub rotation: String,
    pub mirror: String,
    pub sub_regions: Vec<SubRegion>,
}

fn rot(i: i32) -> String {
    ROTATIONS
        .get(i as usize)
        .filter(|_| i >= 0)
        .unwrap_or(&"NONE")
        .to_string()
}
fn mir(i: i32) -> String {
    MIRRORS
        .get(i as usize)
        .filter(|_| i >= 0)
        .unwrap_or(&"NONE")
        .to_string()
}
fn has(f: &[&str], k: &str) -> bool {
    f.contains(&k)
}

/// `readPosition(r, features, p)`.
pub fn read_position(r: &mut Reader, f: &[&str], p: &mut Placement) -> Res<()> {
    p.pos = r.pos()?;
    p.dimension = r.utf(256)?;
    p.rotation = rot(r.int()?);
    p.mirror = mir(r.int()?);
    p.sub_regions = Vec::new();
    if has(f, "CORE_EX") {
        let n = r.int()?;
        if !(0..=4096).contains(&n) {
            return Err(format!("bad sub-region count {n}"));
        }
        for _ in 0..n {
            let name = r.utf(256)?;
            let pos = r.pos()?;
            let rotation = rot(r.int()?);
            let mirror = mir(r.int()?);
            p.sub_regions.push(SubRegion {
                name,
                pos,
                rotation,
                mirror,
            });
        }
    }
    Ok(())
}

/// `readMetadata(r, features)`.
pub fn read_metadata(r: &mut Reader, f: &[&str]) -> Res<Placement> {
    let mut p = Placement {
        id: r.uuid()?,
        file_name: r.utf(256)?,
        hash: r.uuid()?,
        ..Default::default()
    };
    if has(f, "DISPLAY_NAME") {
        p.name = Some(r.utf(256)?);
    }
    if has(f, "CORE_EX") {
        p.owner = Some(r.uuid()?);
        p.owner_name = Some(r.utf(64)?);
        p.last_modified_by = Some(r.uuid()?);
        p.last_modified_name = Some(r.utf(64)?);
    }
    if has(f, "VERSION") {
        p.litematic_version = Some(r.varint()?);
        p.data_version = Some(r.varint()?);
    }
    read_position(r, f, &mut p)?;
    Ok(p)
}

fn or_empty<'a>(a: &'a Option<String>, b: &'a str) -> &'a str {
    a.as_deref().filter(|s| !s.is_empty()).unwrap_or(b)
}
fn idx(list: &[&str], v: &str) -> i32 {
    list.iter().position(|x| *x == v).map_or(0, |p| p as i32)
}

/// `writePosition(w, p, features)`.
pub fn write_position(w: &mut Writer, p: &Placement, f: &[&str]) {
    w.pos(p.pos)
        .utf(&p.dimension)
        .int(idx(&ROTATIONS, &p.rotation))
        .int(idx(&MIRRORS, &p.mirror));
    if has(f, "CORE_EX") {
        w.int(p.sub_regions.len() as i32);
        for q in &p.sub_regions {
            w.utf(&q.name)
                .pos(q.pos)
                .int(idx(&ROTATIONS, &q.rotation))
                .int(idx(&MIRRORS, &q.mirror));
        }
    }
}

/// `writeMetadata(p, features)`.
pub fn write_metadata(p: &Placement, f: &[&str]) -> Vec<u8> {
    let mut w = Writer::default();
    w.uuid(Some(&p.id)).utf(&p.file_name).uuid(Some(&p.hash));
    if has(f, "DISPLAY_NAME") {
        w.utf(or_empty(&p.name, &p.file_name));
    }
    if has(f, "CORE_EX") {
        let lmb = p
            .last_modified_by
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(p.owner.as_deref());
        let lmn = or_empty(&p.last_modified_name, or_empty(&p.owner_name, ""));
        w.uuid(p.owner.as_deref())
            .utf(or_empty(&p.owner_name, ""))
            .uuid(lmb)
            .utf(lmn);
    }
    if has(f, "VERSION") {
        w.varint(p.litematic_version.unwrap_or(0) as u32)
            .varint(p.data_version.unwrap_or(0) as u32);
    }
    write_position(&mut w, p, f);
    w.done()
}

// ---------------------------------------------------------------------------------------------------------------- client

/// What the client tells its owner (the JS emitter's events, the outcomes of downloads and uploads).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready(Vec<Placement>),
    Placement(Box<Placement>),
    Removed(String),
    Message { ty: String, text: String },
    Downloaded { id: String, file: Vec<u8> },
    DownloadFailed { id: String, why: String },
    Uploaded { id: String, already: bool },
    UploadFailed { id: String, why: String },
    ErrorPacket { ty: String, why: String },
    Log(String),
}

struct Download {
    chunks: Vec<u8>,
    size: usize,
    hash: String,
    /// its promise was rejected (a bad chunk length) while it stays listed, as in JS: no later outcome is reported
    failed: bool,
}
struct Upload {
    file: Vec<u8>,
    offset: usize,
    placement: Placement,
}

/// The client's state.
#[derive(Default)]
pub struct Syncmatica {
    pub placements: crate::work::ordmap::OrdMap<String, Placement>,
    pub ready: bool,
    pub server_version: Option<String>,
    pub server_features: Option<Vec<String>>,
    downloads: HashMap<String, Download>,
    uploads: HashMap<String, Upload>,
    pub log: VecDeque<String>,
    pub events: Vec<Event>,
}

impl Syncmatica {
    fn note(&mut self, s: String) {
        self.log.push_back(s.clone());
        if self.log.len() > 200 {
            self.log.pop_front();
        }
        self.events.push(Event::Log(s));
    }
    fn send(&self, out: &mut dyn FnMut(&[u8]), ty: &str, body: &[u8]) {
        if let Ok(p) = encode(ty, body) {
            out(&p);
        }
    }

    /// `receive(buf)`: one inbound payload; a bad packet is noted and dropped. `out` sends a payload on the channel.
    pub fn receive(&mut self, buf: &[u8], out: &mut dyn FnMut(&[u8])) {
        let (ty, id, body) = match decode(buf) {
            Ok(m) => m,
            Err(e) => return self.note(format!("undecodable payload: {e}")),
        };
        let Some(ty) = ty else {
            return self.note(format!("unknown sub-channel {id}"));
        };
        let mut r = Reader::new(body);
        if let Err(e) = self.handle(ty, &mut r, out) {
            self.note(format!("{ty}: {e}"));
            self.events.push(Event::ErrorPacket {
                ty: ty.into(),
                why: e,
            });
        }
    }

    fn handle(&mut self, ty: &str, r: &mut Reader, out: &mut dyn FnMut(&[u8])) -> Res<()> {
        let f = &FEATURES[..];
        match ty {
            "register_version" => {
                self.server_version = Some(r.utf(64)?);
                self.send(
                    out,
                    "register_version",
                    &Writer::default().utf(VERSION).done(),
                );
            }
            "feature_request" => self.send(
                out,
                "feature",
                &Writer::default().utf(&FEATURES.join("\n")).done(),
            ),
            "feature" => {
                let mut f: Vec<String> = Vec::new();
                for x in r.utf(32767)?.split('\n').filter(|s| !s.is_empty()) {
                    if !f.iter().any(|y| y == x) {
                        f.push(x.to_string());
                    }
                }
                self.server_features = Some(f);
            }
            "confirm_user" => {
                let n = r.int()?;
                if !(0..=10000).contains(&n) {
                    return Err(format!("bad placement count {n}"));
                }
                for _ in 0..n {
                    let p = read_metadata(r, f)?;
                    self.placements.set(p.id.clone(), p);
                }
                self.ready = true;
                self.events
                    .push(Event::Ready(self.placements.values().cloned().collect()));
            }
            "register_metadata" => {
                let p = read_metadata(r, f)?;
                self.placements.set(p.id.clone(), p.clone());
                self.events.push(Event::Placement(Box::new(p)));
            }
            "remove_syncmatic" => {
                let id = r.uuid()?;
                self.placements.delete(&id);
                self.events.push(Event::Removed(id));
            }
            "modify" => {
                let id = r.uuid()?;
                let Some(mut p) = self.placements.get(&id).cloned() else {
                    return Err(format!("modify of unknown placement {id}"));
                };
                // JS changes the stored object field by field: what was read before an error stays
                let res = read_position(r, f, &mut p);
                let mut res2 = Ok(());
                if res.is_ok() && r.left() >= 16 {
                    match r.uuid() {
                        Ok(u) => {
                            p.last_modified_by = Some(u);
                            match r.utf(64) {
                                Ok(n) => p.last_modified_name = Some(n),
                                Err(e) => res2 = Err(e),
                            }
                        }
                        Err(e) => res2 = Err(e),
                    }
                }
                self.placements.set(id, p.clone());
                res?;
                res2?;
                self.events.push(Event::Placement(Box::new(p)));
            }
            "mesage" => {
                let t = r.utf(32)?;
                let text = r.utf(1024)?;
                self.events.push(Event::Message { ty: t, text });
            }
            "send_litematic" => self.chunk(r, out)?,
            "finished_litematic" => {
                let id = r.uuid()?;
                self.finish(&id);
            }
            "cancel_litematic" => {
                let id = r.uuid()?;
                if self.downloads.remove(&id).is_some_and(|d| !d.failed) {
                    self.events.push(Event::DownloadFailed {
                        id,
                        why: "the server cancelled the download".into(),
                    });
                }
            }
            "request_download" => {
                let id = r.uuid()?;
                self.upload(&id, out);
            }
            "received_litematic" => {
                let id = r.uuid()?;
                self.upload(&id, out);
            }
            _ => {}
        }
        Ok(())
    }

    /// `fetch(id)`: start a download; the payload to send (None: unknown placement, or a download of it runs already).
    pub fn fetch(&mut self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(p) = self.placements.get(&id.to_string()) else {
            return Err(format!("unknown placement {id}"));
        };
        if self.downloads.contains_key(id) {
            return Ok(None);
        }
        let hash = p.hash.clone();
        self.downloads.insert(
            id.to_string(),
            Download {
                chunks: Vec::new(),
                size: 0,
                hash,
                failed: false,
            },
        );
        Ok(encode("request_download", &Writer::default().uuid(Some(id)).done()).ok())
    }
    /// The download's timeout passed (60 s in JS).
    pub fn expire_download(&mut self, id: &str) {
        if self.downloads.remove(id).is_some_and(|d| !d.failed) {
            self.events.push(Event::DownloadFailed {
                id: id.into(),
                why: format!("download of {id} timed out"),
            });
        }
    }
    fn chunk(&mut self, r: &mut Reader, out: &mut dyn FnMut(&[u8])) -> Res<()> {
        let id = r.uuid()?;
        let n = r.int()?;
        if !self.downloads.contains_key(&id) {
            self.note(format!("chunk of {id} without a download"));
            return Ok(());
        }
        let d = self.downloads.get_mut(&id).ok_or("gone")?;
        if n < 0 || n as usize > r.left() {
            // JS rejects the promise and keeps the download (later chunks still arrive)
            if !d.failed {
                d.failed = true;
                self.events.push(Event::DownloadFailed {
                    id,
                    why: format!("bad chunk length {n}"),
                });
            }
            return Ok(());
        }
        d.size += n as usize;
        if d.size > MAX_FILE {
            let failed = d.failed;
            self.downloads.remove(&id);
            if !failed {
                self.events.push(Event::DownloadFailed {
                    id,
                    why: "litematic larger than 32 MiB".into(),
                });
            }
            return Ok(());
        }
        let b = r.bytes(n as i64)?;
        d.chunks.extend_from_slice(b);
        self.send(
            out,
            "received_litematic",
            &Writer::default().uuid(Some(&id)).done(),
        );
        Ok(())
    }
    fn finish(&mut self, id: &str) {
        let Some(d) = self.downloads.remove(id) else {
            return;
        };
        if d.failed {
            return;
        }
        let got = hash_of(&d.chunks);
        if got != d.hash {
            self.events.push(Event::DownloadFailed {
                id: id.into(),
                why: format!(
                    "hash mismatch: the server announced {}, the file is {got}",
                    d.hash
                ),
            });
            return;
        }
        self.events.push(Event::Downloaded {
            id: id.into(),
            file: d.chunks,
        });
    }

    /// `share(...)`: publish a file as a placement under the id `id` (JS: crypto.randomUUID). The payload to send.
    pub fn share(&mut self, id: &str, file: Vec<u8>, p: Placement) -> Result<Vec<u8>, String> {
        if !self.ready {
            return Err("not connected to the Syncmatica list yet".into());
        }
        let hash = hash_of(&file);
        let placement = Placement {
            id: id.into(),
            hash,
            ..p
        };
        let payload = encode("register_metadata", &write_metadata(&placement, &FEATURES))?;
        self.uploads.insert(
            id.into(),
            Upload {
                file,
                offset: 0,
                placement,
            },
        );
        Ok(payload)
    }
    /// The share's idle wait passed (6 s in JS): no request came, the server had the file.
    pub fn upload_idle(&mut self, id: &str) {
        if self.uploads.get(id).is_some_and(|u| u.offset == 0) {
            self.uploads.remove(id);
            self.events.push(Event::Uploaded {
                id: id.into(),
                already: true,
            });
        }
    }
    /// The placement a share registered (while it is uploading).
    pub fn uploading(&self, id: &str) -> Option<&Placement> {
        self.uploads.get(id).map(|u| &u.placement)
    }
    fn upload(&mut self, id: &str, out: &mut dyn FnMut(&[u8])) {
        let Some(u) = self.uploads.get_mut(id) else {
            return;
        };
        if u.offset >= u.file.len() {
            self.uploads.remove(id);
            self.send(
                out,
                "finished_litematic",
                &Writer::default().uuid(Some(id)).done(),
            );
            self.events.push(Event::Uploaded {
                id: id.into(),
                already: false,
            });
            return;
        }
        let end = (u.offset + CHUNK).min(u.file.len());
        let part = u.file[u.offset..end].to_vec();
        u.offset = end;
        let body = Writer::default()
            .uuid(Some(id))
            .int(part.len() as i32)
            .bytes(&part)
            .done();
        self.send(out, "send_litematic", &body);
    }
}

/// The channel handler: payloads in play go to the client; replies go out on the same channel.
pub struct SyncmaticaChannel(pub std::sync::Arc<std::sync::Mutex<Syncmatica>>);
impl Channel for SyncmaticaChannel {
    fn payload(&mut self, _state: State, data: &[u8], reply: &mut dyn FnMut(&str, &[u8])) {
        // (JS listens to custom_payload in every state)
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.receive(data, &mut |b| reply(CHANNEL, b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(s: &str) -> Vec<u8> {
        node_hex(s)
    }
    // golden packets of a real Syncmatica 0.3.20 server (tests/test_syncmatica_pure.js)
    const REGISTER_VERSION: &str =
        "1b73796e636d61746963613a72656769737465725f76657273696f6e06302e332e3230";
    const FEATURE_REQUEST: &str = "1a73796e636d61746963613a666561747572655f72657175657374";
    const CONFIRM_USER: &str = "1773796e636d61746963613a636f6e6669726d5f75736572000000018452b188941f487aa5dbc4c2a9cbf32217656173792d69726f6e6661726d2e6c6974656d617469631552a91f5d863592bcb08d688ffa424c0d656173792d69726f6e6661726d734c8e1006c737ad99716f79965693a106536569615f59734c8e1006c737ad99716f79965693a106536569615f59079f2700004fc0000f7041136d696e6563726166743a6f766572776f726c64000000000000000000000000";

    #[test]
    fn golden_packets_decode_and_encode_byte_for_byte() {
        let rv = hex(REGISTER_VERSION);
        let (ty, _, body) = decode(&rv).unwrap();
        assert_eq!(ty, Some("register_version"));
        assert_eq!(Reader::new(body).utf(32767).unwrap(), "0.3.20");
        assert_eq!(
            decode(&hex(FEATURE_REQUEST)).unwrap().0,
            Some("feature_request")
        );
        let cu = hex(CONFIRM_USER);
        let (ty, _, body) = decode(&cu).unwrap();
        assert_eq!(ty, Some("confirm_user"));
        let mut r = Reader::new(body);
        assert_eq!(r.int().unwrap(), 1);
        let p = read_metadata(&mut r, &FEATURES).unwrap();
        assert_eq!(r.left(), 0);
        assert_eq!(p.id, "8452b188-941f-487a-a5db-c4c2a9cbf322");
        assert_eq!(p.file_name, "easy-ironfarm.litematic");
        assert_eq!(p.owner_name.as_deref(), Some("Seia_Y"));
        assert_eq!((p.litematic_version, p.data_version), (Some(7), Some(5023)));
        assert_eq!(p.pos, (319, 65, 247));
        let at = CONFIRM_USER.find("8452b188").unwrap();
        assert_eq!(write_metadata(&p, &FEATURES), hex(&CONFIRM_USER[at..]));
        assert_eq!(
            encode("register_version", &Writer::default().utf("0.3.20").done()).unwrap(),
            hex(REGISTER_VERSION)
        );
        for q in [
            (0, 0, 0),
            (319, 65, 247),
            (-1, -64, -1),
            (-30000000, 2047, 29999999),
            (5, -2048, -7),
        ] {
            assert_eq!(unpack_pos(pack_pos(q)), q);
        }
    }

    #[test]
    fn a_session_lists_downloads_in_chunks_and_shares() {
        let mut c = Syncmatica::default();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        c.receive(&hex(REGISTER_VERSION), &mut |b| sent.push(b.to_vec()));
        assert_eq!(
            decode(&sent.pop().unwrap()).unwrap().0,
            Some("register_version")
        );
        c.receive(&hex(FEATURE_REQUEST), &mut |b| sent.push(b.to_vec()));
        assert_eq!(decode(&sent.pop().unwrap()).unwrap().0, Some("feature"));
        c.receive(&hex(CONFIRM_USER), &mut |b| sent.push(b.to_vec()));
        assert!(c.ready);
        let id = c.placements.keys().next().unwrap().clone();
        let file = vec![7u8; 40000];
        c.placements.get_mut(&id).unwrap().hash = hash_of(&file);
        let req = c.fetch(&id).unwrap().unwrap();
        assert_eq!(decode(&req).unwrap().0, Some("request_download"));
        for part in file.chunks(CHUNK) {
            let p = encode(
                "send_litematic",
                &Writer::default()
                    .uuid(Some(&id))
                    .int(part.len() as i32)
                    .bytes(part)
                    .done(),
            )
            .unwrap();
            c.receive(&p, &mut |b| sent.push(b.to_vec()));
            assert_eq!(
                decode(&sent.pop().unwrap()).unwrap().0,
                Some("received_litematic")
            );
        }
        c.receive(
            &encode(
                "finished_litematic",
                &Writer::default().uuid(Some(&id)).done(),
            )
            .unwrap(),
            &mut |b| sent.push(b.to_vec()),
        );
        assert!(c
            .events
            .iter()
            .any(|e| matches!(e, Event::Downloaded { file: f, .. } if *f == file)));
        // a share: register_metadata, then the server asks and acks
        let reg = c
            .share(
                "00000000-0000-4000-8000-000000000001",
                vec![1u8; 20000],
                Placement {
                    file_name: "x.litematic".into(),
                    dimension: "minecraft:overworld".into(),
                    rotation: "NONE".into(),
                    mirror: "NONE".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(decode(&reg).unwrap().0, Some("register_metadata"));
        let uid = "00000000-0000-4000-8000-000000000001";
        c.receive(
            &encode(
                "request_download",
                &Writer::default().uuid(Some(uid)).done(),
            )
            .unwrap(),
            &mut |b| sent.push(b.to_vec()),
        );
        assert_eq!(
            decode(&sent.pop().unwrap()).unwrap().0,
            Some("send_litematic")
        );
        c.receive(
            &encode(
                "received_litematic",
                &Writer::default().uuid(Some(uid)).done(),
            )
            .unwrap(),
            &mut |b| sent.push(b.to_vec()),
        );
        assert_eq!(
            decode(&sent.pop().unwrap()).unwrap().0,
            Some("send_litematic")
        );
        c.receive(
            &encode(
                "received_litematic",
                &Writer::default().uuid(Some(uid)).done(),
            )
            .unwrap(),
            &mut |b| sent.push(b.to_vec()),
        );
        assert_eq!(
            decode(&sent.pop().unwrap()).unwrap().0,
            Some("finished_litematic")
        );
        assert!(c
            .events
            .iter()
            .any(|e| matches!(e, Event::Uploaded { already: false, .. })));
    }
}
