//! Network NBT (nameless root since 1.20.2), as prismarine-nbt's `anonymousNbt`: text components, item data, registry entries, heightmaps.
//! JSON shape: `{type, value}` with compound values `{name: {type, value}}` and lists `{type: <element type>, value: [payloads]}`.

use super::codec::{Error, Reader, Res, Wr};
use super::json::Json;

const MAX_NBT_DEPTH: u32 = 512;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Nbt {
    #[default]
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    /// element tag id and the elements (all of that tag)
    List(u8, Vec<Nbt>),
    /// in wire order
    Compound(Vec<(String, Nbt)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

const NAMES: [&str; 13] = [
    "end",
    "byte",
    "short",
    "int",
    "long",
    "float",
    "double",
    "byteArray",
    "string",
    "list",
    "compound",
    "intArray",
    "longArray",
];

impl Nbt {
    pub fn tag(&self) -> u8 {
        match self {
            Nbt::End => 0,
            Nbt::Byte(_) => 1,
            Nbt::Short(_) => 2,
            Nbt::Int(_) => 3,
            Nbt::Long(_) => 4,
            Nbt::Float(_) => 5,
            Nbt::Double(_) => 6,
            Nbt::ByteArray(_) => 7,
            Nbt::String(_) => 8,
            Nbt::List(..) => 9,
            Nbt::Compound(_) => 10,
            Nbt::IntArray(_) => 11,
            Nbt::LongArray(_) => 12,
        }
    }
    /// Field of a compound by name.
    pub fn get(&self, k: &str) -> Option<&Nbt> {
        match self {
            Nbt::Compound(m) => m.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn read_anon(r: &mut Reader) -> Res<Nbt> {
        let t = r.u8()?;
        Self::payload(r, t, 0)
    }
    fn name(r: &mut Reader) -> Res<String> {
        let n = r.u16()? as usize;
        Ok(String::from_utf8_lossy(r.bytes(n)?).into_owned())
    }
    fn arr_len(r: &mut Reader) -> Res<usize> {
        let n = r.i32()?;
        if n < 0 || n as usize > r.remaining() {
            return Err(Error(format!("nbt: bad array length {n}")));
        }
        Ok(n as usize)
    }
    fn payload(r: &mut Reader, t: u8, depth: u32) -> Res<Nbt> {
        if depth > MAX_NBT_DEPTH {
            return Err(Error::new("nbt: too deep"));
        }
        Ok(match t {
            0 => Nbt::End,
            1 => Nbt::Byte(r.i8()?),
            2 => Nbt::Short(r.i16()?),
            3 => Nbt::Int(r.i32()?),
            4 => Nbt::Long(r.i64()?),
            5 => Nbt::Float(r.f32()?),
            6 => Nbt::Double(r.f64()?),
            7 => {
                let n = Self::arr_len(r)?;
                Nbt::ByteArray(r.bytes(n)?.iter().map(|b| *b as i8).collect())
            }
            8 => Nbt::String(Self::name(r)?),
            9 => {
                let et = r.u8()?;
                if et > 12 {
                    return Err(Error(format!("nbt: bad list tag {et}")));
                }
                let n = r.i32()?;
                if n < 0
                    || n as i64 > super::codec::MAX_COUNT
                    || (et != 0 && n as usize > r.remaining())
                {
                    return Err(Error(format!("nbt: bad list length {n}")));
                }
                let mut v = Vec::with_capacity((n as usize).min(4096));
                for _ in 0..n {
                    v.push(Self::payload(r, et, depth + 1)?);
                }
                Nbt::List(et, v)
            }
            10 => {
                let mut m = Vec::new();
                loop {
                    let t = r.u8()?;
                    if t == 0 {
                        break;
                    }
                    if t > 12 {
                        return Err(Error(format!("nbt: bad tag {t}")));
                    }
                    let k = Self::name(r)?;
                    m.push((k, Self::payload(r, t, depth + 1)?));
                }
                Nbt::Compound(m)
            }
            11 => {
                let n = Self::arr_len(r)?;
                Nbt::IntArray(r.vec(n, |r| r.i32())?)
            }
            12 => {
                let n = Self::arr_len(r)?;
                Nbt::LongArray(r.vec(n, |r| r.i64())?)
            }
            _ => return Err(Error(format!("nbt: bad tag {t}"))),
        })
    }
    /// Writes the nameless form: tag byte then payload.
    pub fn write(&self, w: &mut Vec<u8>) {
        w.push(self.tag());
        self.write_payload(w);
    }
    fn write_name(w: &mut Vec<u8>, s: &str) {
        w.w_u16(s.len() as u16);
        w.extend_from_slice(s.as_bytes());
    }
    fn write_payload(&self, w: &mut Vec<u8>) {
        match self {
            Nbt::End => {}
            Nbt::Byte(v) => w.w_i8(*v),
            Nbt::Short(v) => w.w_i16(*v),
            Nbt::Int(v) => w.w_i32(*v),
            Nbt::Long(v) => w.w_i64(*v),
            Nbt::Float(v) => w.w_f32(*v),
            Nbt::Double(v) => w.w_f64(*v),
            Nbt::ByteArray(v) => {
                w.w_i32(v.len() as i32);
                w.extend(v.iter().map(|b| *b as u8));
            }
            Nbt::String(s) => Self::write_name(w, s),
            Nbt::List(t, v) => {
                w.push(*t);
                w.w_i32(v.len() as i32);
                for e in v {
                    e.write_payload(w);
                }
            }
            Nbt::Compound(m) => {
                for (k, v) in m {
                    w.push(v.tag());
                    Self::write_name(w, k);
                    v.write_payload(w);
                }
                w.push(0);
            }
            Nbt::IntArray(v) => {
                w.w_i32(v.len() as i32);
                for x in v {
                    w.w_i32(*x);
                }
            }
            Nbt::LongArray(v) => {
                w.w_i32(v.len() as i32);
                for x in v {
                    w.w_i64(*x);
                }
            }
        }
    }
    /// `{type, value}` as prismarine-nbt (value absent for end).
    pub fn to_json(&self) -> Json {
        let mut o = vec![(
            "type".to_string(),
            Json::Str(NAMES[self.tag() as usize].to_string()),
        )];
        if !matches!(self, Nbt::End) {
            o.push(("value".to_string(), self.payload_json()));
        }
        Json::Obj(o)
    }
    fn payload_json(&self) -> Json {
        match self {
            Nbt::End => Json::Null,
            Nbt::Byte(v) => Json::Num(*v as f64),
            Nbt::Short(v) => Json::Num(*v as f64),
            Nbt::Int(v) => Json::Num(*v as f64),
            Nbt::Long(v) => Json::Str(v.to_string()),
            Nbt::Float(v) => Json::Num(*v as f64),
            Nbt::Double(v) => Json::Num(*v),
            Nbt::ByteArray(v) => Json::Arr(v.iter().map(|x| Json::Num(*x as f64)).collect()),
            Nbt::String(s) => Json::Str(s.clone()),
            Nbt::List(t, v) => Json::Obj(vec![
                (
                    "type".into(),
                    Json::Str(NAMES.get(*t as usize).copied().unwrap_or("end").into()),
                ),
                (
                    "value".into(),
                    Json::Arr(v.iter().map(|e| e.payload_json()).collect()),
                ),
            ]),
            Nbt::Compound(m) => {
                Json::Obj(m.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
            }
            Nbt::IntArray(v) => Json::Arr(v.iter().map(|x| Json::Num(*x as f64)).collect()),
            Nbt::LongArray(v) => Json::Arr(v.iter().map(|x| Json::Str(x.to_string())).collect()),
        }
    }
    pub fn from_json(j: &Json) -> Res<Nbt> {
        let _d = super::json::json_depth()?;
        let t = j.get("type").string()?;
        let tag = NAMES
            .iter()
            .position(|n| *n == t)
            .ok_or_else(|| Error(format!("nbt: unknown type {t}")))? as u8;
        Self::payload_from_json(tag, j.get("value"))
    }
    fn payload_from_json(tag: u8, v: &Json) -> Res<Nbt> {
        Ok(match tag {
            0 => Nbt::End,
            1 => Nbt::Byte(v.j_i8()?),
            2 => Nbt::Short(v.j_i16()?),
            3 => Nbt::Int(v.j_i32()?),
            4 => Nbt::Long(v.j_i64()?),
            5 => Nbt::Float(v.j_f32()?),
            6 => Nbt::Double(v.j_f64()?),
            7 => Nbt::ByteArray(v.arr()?.iter().map(|x| x.j_i8()).collect::<Res<_>>()?),
            8 => Nbt::String(v.string()?),
            9 => {
                let _d = super::json::json_depth()?;
                let t = v.get("type").string()?;
                let et = NAMES
                    .iter()
                    .position(|n| *n == t)
                    .ok_or_else(|| Error(format!("nbt: unknown type {t}")))?
                    as u8;
                Nbt::List(
                    et,
                    v.get("value")
                        .arr()?
                        .iter()
                        .map(|x| Self::payload_from_json(et, x))
                        .collect::<Res<_>>()?,
                )
            }
            10 => match v {
                Json::Obj(m) => Nbt::Compound(
                    m.iter()
                        .map(|(k, x)| Ok((k.clone(), Self::from_json(x)?)))
                        .collect::<Res<_>>()?,
                ),
                _ => return Err(Error::new("nbt: compound value is not an object")),
            },
            11 => Nbt::IntArray(v.arr()?.iter().map(|x| x.j_i32()).collect::<Res<_>>()?),
            12 => Nbt::LongArray(v.arr()?.iter().map(|x| x.j_i64()).collect::<Res<_>>()?),
            _ => return Err(Error::new("nbt: bad tag")),
        })
    }
    /// Plain text of a text component (string or compound with `text`/`translate` and `extra`), for logs and chat.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.text_into(&mut s, 0);
        s
    }
    fn text_into(&self, s: &mut String, d: u32) {
        if d > 64 {
            return;
        }
        match self {
            Nbt::String(t) => s.push_str(t),
            Nbt::Compound(_) => {
                if let Some(Nbt::String(t)) = self.get("text").or_else(|| self.get("")) {
                    s.push_str(t);
                } else if let Some(Nbt::String(t)) = self.get("translate") {
                    s.push_str(t);
                    if let Some(Nbt::List(_, w)) = self.get("with") {
                        for x in w {
                            s.push(' ');
                            x.text_into(s, d + 1);
                        }
                    }
                }
                if let Some(Nbt::List(_, e)) = self.get("extra") {
                    for x in e {
                        x.text_into(s, d + 1);
                    }
                }
            }
            Nbt::List(_, e) => {
                for x in e {
                    x.text_into(s, d + 1);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let n = Nbt::Compound(vec![
            ("text".into(), Nbt::String("hi".into())),
            (
                "l".into(),
                Nbt::List(4, vec![Nbt::Long(-5), Nbt::Long(1 << 40)]),
            ),
            (
                "c".into(),
                Nbt::List(10, vec![Nbt::Compound(vec![("x".into(), Nbt::Byte(1))])]),
            ),
            ("a".into(), Nbt::LongArray(vec![1, -1])),
        ]);
        let mut w = Vec::new();
        n.write(&mut w);
        let back = Nbt::read_anon(&mut Reader::new(&w)).unwrap();
        assert_eq!(back, n);
        assert_eq!(Nbt::from_json(&n.to_json()).unwrap(), n);
        assert_eq!(n.text(), "hi");
        // hostile depth: nested lists
        let mut d = Vec::new();
        for _ in 0..2000 {
            d.extend_from_slice(&[9, 0, 0, 0, 1]);
        }
        let mut r = Reader::new(&d);
        assert!(Nbt::payload(&mut r, 9, 0).is_err());
    }
}
