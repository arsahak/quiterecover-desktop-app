//! Minimal reader for macOS Finder `.DS_Store` files.
//!
//! Only used to read the "Put Back" records Finder writes in the Trash:
//! `ptbL` (original folder, relative to the volume) and `ptbN` (original name).
//! Format: a buddy-allocated B-tree, see https://wiki.mozilla.org/DS_Store_File_Format

use std::collections::HashMap;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PutBack {
    pub folder: Option<String>,
    pub name: Option<String>,
}

struct Cur<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Cur<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.p)?;
        self.p += 1;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        let s = self.b.get(self.p..self.p + 4)?;
        self.p += 4;
        Some(u32::from_be_bytes(s.try_into().ok()?))
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.p..self.p.checked_add(n)?)?;
        self.p += n;
        Some(s)
    }
    fn utf16(&mut self, chars: usize) -> Option<String> {
        let raw = self.take(chars.checked_mul(2)?)?;
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

pub fn parse(data: &[u8]) -> Option<HashMap<String, PutBack>> {
    if data.len() < 36 || &data[4..8] != b"Bud1" {
        return None;
    }
    let mut head = Cur { b: data, p: 8 };
    let info_off = head.u32()? as usize + 4;
    let info_size = head.u32()? as usize;
    let info = data.get(info_off..info_off.checked_add(info_size)?)?;

    let mut c = Cur { b: info, p: 0 };
    let count = c.u32()? as usize;
    let _unknown = c.u32()?;
    if count > 1_000_000 {
        return None;
    }
    let padded = count.div_ceil(256) * 256;
    let mut addrs = Vec::with_capacity(count);
    for i in 0..padded {
        let a = c.u32()?;
        if i < count {
            addrs.push(a);
        }
    }
    let toc_count = c.u32()?;
    let mut dsdb = None;
    for _ in 0..toc_count {
        let len = c.u8()? as usize;
        let name = c.take(len)?;
        let value = c.u32()?;
        if name == b"DSDB" {
            dsdb = Some(value as usize);
        }
    }

    let block = |id: usize| -> Option<&[u8]> {
        let addr = *addrs.get(id)?;
        let off = (addr & !0x1f) as usize + 4;
        let size = 1usize << (addr & 0x1f);
        data.get(off..off.checked_add(size)?.min(data.len()))
    };

    let mut db = Cur {
        b: block(dsdb?)?,
        p: 0,
    };
    let root = db.u32()? as usize;

    let mut out: HashMap<String, PutBack> = HashMap::new();
    let mut stack = vec![root];
    let mut visited = 0usize;
    while let Some(node) = stack.pop() {
        visited += 1;
        if visited > 100_000 {
            break;
        }
        let mut n = Cur {
            b: block(node)?,
            p: 0,
        };
        let next = n.u32()? as usize;
        let count = n.u32()?;
        for _ in 0..count {
            if next != 0 {
                stack.push(n.u32()? as usize);
            }
            read_record(&mut n, &mut out)?;
        }
        if next != 0 {
            stack.push(next);
        }
    }
    Some(out)
}

fn read_record(c: &mut Cur, out: &mut HashMap<String, PutBack>) -> Option<()> {
    let nlen = c.u32()? as usize;
    let file = c.utf16(nlen)?;
    let code = c.take(4)?;
    let ty = c.take(4)?;
    let value: Option<String> = match ty {
        b"bool" => {
            c.take(1)?;
            None
        }
        b"long" | b"shor" | b"type" => {
            c.take(4)?;
            None
        }
        b"comp" | b"dutc" => {
            c.take(8)?;
            None
        }
        b"blob" => {
            let len = c.u32()? as usize;
            c.take(len)?;
            None
        }
        b"ustr" => {
            let len = c.u32()? as usize;
            Some(c.utf16(len)?)
        }
        _ => return None,
    };
    if let Some(v) = value {
        match code {
            b"ptbL" => out.entry(file).or_default().folder = Some(v),
            b"ptbN" => out.entry(file).or_default().name = Some(v),
            _ => {}
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a one-leaf .DS_Store the way Finder lays it out.
    fn build(records: &[(&str, &[u8; 4], &str)]) -> Vec<u8> {
        fn utf16(s: &str) -> Vec<u8> {
            s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
        }
        let mut leaf = Vec::new();
        leaf.extend(0u32.to_be_bytes());
        leaf.extend((records.len() as u32).to_be_bytes());
        for (file, code, val) in records {
            leaf.extend((file.encode_utf16().count() as u32).to_be_bytes());
            leaf.extend(utf16(file));
            leaf.extend(*code);
            leaf.extend(b"ustr");
            leaf.extend((val.encode_utf16().count() as u32).to_be_bytes());
            leaf.extend(utf16(val));
        }
        // Blocks: 0 = info, 1 = DSDB header, 2 = leaf. Each placed at a 4 KiB slot.
        let slot = 4096usize;
        let addr = |i: usize| ((slot * (i + 1)) as u32) | 12; // size 2^12
        let mut info = Vec::new();
        info.extend(3u32.to_be_bytes());
        info.extend(0u32.to_be_bytes());
        for i in 0..256 {
            info.extend(if i < 3 { addr(i) } else { 0 }.to_be_bytes());
        }
        info.extend(1u32.to_be_bytes());
        info.push(4);
        info.extend(b"DSDB");
        info.extend(1u32.to_be_bytes());
        let mut dsdb = Vec::new();
        for v in [2u32, 0, records.len() as u32, 1, 0x1000] {
            dsdb.extend(v.to_be_bytes());
        }
        let mut f = vec![0u8; 4 + slot * 4];
        f[0..4].copy_from_slice(&1u32.to_be_bytes());
        f[4..8].copy_from_slice(b"Bud1");
        f[8..12].copy_from_slice(&(slot as u32).to_be_bytes());
        f[12..16].copy_from_slice(&(info.len() as u32).to_be_bytes());
        for (i, b) in [info, dsdb, leaf].iter().enumerate() {
            let off = 4 + slot * (i + 1);
            f[off..off + b.len()].copy_from_slice(b);
        }
        f
    }

    #[test]
    fn reads_put_back_records() {
        let f = build(&[
            ("photo 2.jpg", b"ptbL", "Users/me/Desktop/"),
            ("photo 2.jpg", b"ptbN", "photo.jpg"),
        ]);
        let m = parse(&f).unwrap();
        let pb = &m["photo 2.jpg"];
        assert_eq!(pb.folder.as_deref(), Some("Users/me/Desktop/"));
        assert_eq!(pb.name.as_deref(), Some("photo.jpg"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(b"not a ds store file at all, nope.......").is_none());
    }
}
