//! The per-state table: for each block state id of one registry, its flag bits (flags.rs), its number columns and its collision boxes.
//! Built in JS once per registry (`src/core/table.js`) from the same Block objects the JS code reads, so names, properties and shapes
//! agree with JS by construction. Nothing here depends on a position.

use crate::flags;

pub type Box6 = [f64; 6];
/// A test row: flags, (number column, value) pairs, boxes.
pub type Row = (u64, Vec<(usize, f64)>, Vec<Box6>);

#[derive(Debug, Default, Clone)]
pub struct Table {
    flags: Vec<u64>,
    nums: Vec<f64>,
    shape: Vec<(u32, u32)>,
    boxes: Vec<Box6>,
}

impl Table {
    /// From the uploaded buffers: `ints` 4 per state [flags lo, flags hi, first box, box count], `nums` flags::NUMS per state, `boxes` 6 per box.
    pub fn load(ints: &[u32], nums: &[f64], boxes: &[f64]) -> Result<Table, &'static str> {
        if !ints.len().is_multiple_of(4) || !boxes.len().is_multiple_of(6) {
            return Err("table: buffer length");
        }
        let n = ints.len() / 4;
        if nums.len() != n * flags::NUMS {
            return Err("table: nums length");
        }
        let nb = (boxes.len() / 6) as u64;
        let mut t = Table {
            flags: Vec::with_capacity(n),
            nums: nums.to_vec(),
            shape: Vec::with_capacity(n),
            boxes: boxes.as_chunks::<6>().0.to_vec(),
        };
        for r in ints.as_chunks::<4>().0 {
            if r[2] as u64 + r[3] as u64 > nb {
                return Err("table: box range");
            }
            t.flags.push(r[0] as u64 | (r[1] as u64) << 32);
            t.shape.push((r[2], r[3]));
        }
        Ok(t)
    }

    /// A table from rows (tests).
    pub fn from_rows(rows: &[Row]) -> Table {
        let mut t = Table::default();
        for (f, ns, bs) in rows {
            t.flags.push(*f);
            let mut row = [0.0; flags::NUMS];
            row[flags::N_HARDNESS] = 1.0;
            row[flags::N_LEVEL] = -1.0;
            for &(c, v) in ns {
                row[c] = v;
            }
            t.nums.extend_from_slice(&row);
            t.shape.push((t.boxes.len() as u32, bs.len() as u32));
            t.boxes.extend_from_slice(bs);
        }
        t
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.flags.len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.flags.is_empty()
    }
    /// The flags of a state (0 for an id outside the table: such a state is treated as nothing known).
    #[inline]
    pub fn flags(&self, s: u32) -> u64 {
        self.flags.get(s as usize).copied().unwrap_or(0)
    }
    #[inline]
    pub fn has(&self, s: u32, bits: u64) -> bool {
        self.flags(s) & bits != 0
    }
    #[inline]
    pub fn num(&self, s: u32, col: usize) -> f64 {
        self.nums
            .get(s as usize * flags::NUMS + col)
            .copied()
            .unwrap_or(f64::NAN)
    }
    #[inline]
    pub fn shapes(&self, s: u32) -> &[Box6] {
        match self.shape.get(s as usize) {
            Some(&(a, n)) => &self.boxes[a as usize..(a + n) as usize],
            None => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn load_checks_and_reads() {
        let ints = [
            flags::AIR as u32,
            0,
            0,
            0,
            flags::BLOCK_BOX as u32,
            (flags::W_SOLID >> 32) as u32,
            0,
            1,
        ];
        let mut nums = vec![0.0; 2 * flags::NUMS];
        nums[flags::NUMS + flags::N_HARDNESS] = 1.5;
        let t = Table::load(&ints, &nums, &[0., 0., 0., 1., 1., 1.]).unwrap();
        assert!(t.has(0, flags::AIR) && !t.has(1, flags::AIR));
        assert!(t.has(1, flags::W_SOLID));
        assert_eq!(t.num(1, flags::N_HARDNESS), 1.5);
        assert_eq!(t.shapes(1), &[[0., 0., 0., 1., 1., 1.]]);
        assert_eq!(t.shapes(7).len(), 0);
        assert_eq!(t.flags(99), 0);
        assert!(Table::load(&ints, &nums, &[]).is_err());
    }
}
