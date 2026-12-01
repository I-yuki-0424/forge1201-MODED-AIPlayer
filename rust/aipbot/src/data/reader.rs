//! Reader of the generated binaries (`gen/*.bin`, written by scripts/bot/gen_data.js): a string table, then little-endian fields.

pub(super) struct Rd<'a> {
    b: &'a [u8],
    p: usize,
    strs: Vec<&'a str>,
}

type R<T> = Result<T, String>;

impl<'a> Rd<'a> {
    pub fn new(b: &'a [u8], magic: &[u8; 4]) -> R<Rd<'a>> {
        if b.len() < 8 || &b[..4] != magic {
            return Err(format!(
                "data: bad magic (want {})",
                String::from_utf8_lossy(magic)
            ));
        }
        let mut r = Rd {
            b,
            p: 4,
            strs: Vec::new(),
        };
        let n = r.u32()? as usize;
        r.strs.reserve(n);
        for _ in 0..n {
            let l = r.u16()? as usize;
            let t = r.take(l)?;
            r.strs
                .push(std::str::from_utf8(t).map_err(|e| format!("data: utf-8: {e}"))?);
        }
        Ok(r)
    }

    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let end = self
            .p
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or("data: truncated")?;
        let s = &self.b[self.p..end];
        self.p = end;
        Ok(s)
    }

    pub fn u8(&mut self) -> R<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> R<u16> {
        let t = self.take(2)?;
        Ok(u16::from_le_bytes([t[0], t[1]]))
    }
    pub fn u32(&mut self) -> R<u32> {
        let t = self.take(4)?;
        Ok(u32::from_le_bytes([t[0], t[1], t[2], t[3]]))
    }
    pub fn i32(&mut self) -> R<i32> {
        Ok(self.u32()? as i32)
    }
    pub fn f64(&mut self) -> R<f64> {
        let t = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(t);
        Ok(f64::from_le_bytes(a))
    }
    pub fn bool(&mut self) -> R<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(format!("data: bool {v}")),
        }
    }
    pub fn s(&mut self) -> R<&'a str> {
        let i = self.u16()? as usize;
        self.strs
            .get(i)
            .copied()
            .ok_or_else(|| "data: string index".to_string())
    }
    pub fn string(&mut self) -> R<String> {
        Ok(self.s()?.to_string())
    }
    /// u16 count, then strings.
    pub fn strings(&mut self) -> R<Vec<String>> {
        let n = self.u16()? as usize;
        (0..n).map(|_| self.string()).collect()
    }
    /// u8 present flag, then `strings`.
    pub fn opt_strings(&mut self) -> R<Option<Vec<String>>> {
        if self.bool()? {
            Ok(Some(self.strings()?))
        } else {
            Ok(None)
        }
    }
    pub fn done(&self) -> R<()> {
        if self.p == self.b.len() {
            Ok(())
        } else {
            Err("data: trailing bytes".to_string())
        }
    }
}
