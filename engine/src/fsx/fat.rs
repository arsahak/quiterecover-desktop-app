//! FAT12 / FAT16 / FAT32.
//!
//! Deleting a file on FAT marks the first byte of its directory entry as 0xE5
//! and frees its clusters in the FAT, but leaves its size, date, start cluster
//! and (in the long-name entries) its full name. The data stays on the drive
//! until something new is written over it. The cluster chain is lost, so the
//! file is read back as contiguous clusters, which is how cameras and phones
//! almost always write.

use std::collections::HashSet;

use super::{
    FsHit, Hits, WalkCtx, chance_for, display_dir, runs_from_clusters, skip_dir, skip_file,
    under_prefix,
};
use crate::device::RawDevice;
use crate::model::Chance;
use crate::util::{iso_local, le16, le32};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Fat12,
    Fat16,
    Fat32,
}

pub struct Fat {
    kind: Kind,
    cluster_size: u64,
    fat: Vec<u32>,
    data_start: u64,
    root_off: u64,
    root_len: u64,
    root_cluster: u32,
    max_cluster: u32,
}

struct Entry {
    name: String,
    is_dir: bool,
    start: u32,
    size: u32,
    modified: Option<String>,
    deleted: bool,
}

enum DirSrc {
    FixedRoot,
    Chain(u32),
    Deleted(u32),
}

const MAX_DIR_BYTES: usize = 32 * 1024 * 1024;

impl Fat {
    pub fn open(dev: &RawDevice) -> Option<Self> {
        let bs = dev.read_vec(0, 512).ok()?;
        if bs.len() < 512 || bs[510] != 0x55 || bs[511] != 0xAA {
            return None;
        }
        if &bs[3..11] == b"EXFAT   " || &bs[3..11] == b"NTFS    " {
            return None;
        }
        let bps = le16(&bs, 11) as u64;
        let spc = bs[13] as u64;
        let reserved = le16(&bs, 14) as u64;
        let nfats = bs[16] as u64;
        let root_entries = le16(&bs, 17) as u64;
        let total = match le16(&bs, 19) {
            0 => le32(&bs, 32) as u64,
            n => n as u64,
        };
        let fat_size = match le16(&bs, 22) {
            0 => le32(&bs, 36) as u64,
            n => n as u64,
        };
        if !matches!(bps, 512 | 1024 | 2048 | 4096)
            || spc == 0
            || !spc.is_power_of_two()
            || reserved == 0
            || !(1..=2).contains(&nfats)
            || fat_size == 0
        {
            return None;
        }
        let root_sectors = (root_entries * 32).div_ceil(bps);
        let first_data = reserved + nfats * fat_size + root_sectors;
        if first_data >= total || total * bps > dev.size() + bps * 64 {
            return None;
        }
        let clusters = (total - first_data) / spc;
        let kind = if clusters < 4085 {
            Kind::Fat12
        } else if clusters < 65525 {
            Kind::Fat16
        } else {
            Kind::Fat32
        };
        let entries = clusters as usize + 2;
        let need = match kind {
            Kind::Fat12 => entries * 3 / 2 + 2,
            Kind::Fat16 => entries * 2,
            Kind::Fat32 => entries * 4,
        };
        let raw = dev
            .read_vec(reserved * bps, need.min((fat_size * bps) as usize))
            .ok()?;
        let fat: Vec<u32> = (0..entries)
            .map(|c| match kind {
                Kind::Fat12 => {
                    let o = c * 3 / 2;
                    if o + 1 >= raw.len() {
                        return 0;
                    }
                    let v = le16(&raw, o) as u32;
                    if c & 1 == 1 { v >> 4 } else { v & 0xFFF }
                }
                Kind::Fat16 => raw.get(c * 2..c * 2 + 2).map_or(0, |b| le16(b, 0) as u32),
                Kind::Fat32 => raw
                    .get(c * 4..c * 4 + 4)
                    .map_or(0, |b| le32(b, 0) & 0x0FFF_FFFF),
            })
            .collect();

        Some(Self {
            kind,
            cluster_size: bps * spc,
            fat,
            data_start: first_data * bps,
            root_off: (reserved + nfats * fat_size) * bps,
            root_len: root_sectors * bps,
            root_cluster: if kind == Kind::Fat32 {
                le32(&bs, 44)
            } else {
                0
            },
            max_cluster: clusters as u32 + 1,
        })
    }

    fn valid(&self, c: u32) -> bool {
        c >= 2 && c <= self.max_cluster
    }

    fn is_end(&self, v: u32) -> bool {
        match self.kind {
            Kind::Fat12 => v >= 0xFF8,
            Kind::Fat16 => v >= 0xFFF8,
            Kind::Fat32 => v >= 0x0FFF_FFF8,
        }
    }

    fn offset(&self, c: u32) -> u64 {
        self.data_start + (c as u64 - 2) * self.cluster_size
    }

    /// Clusters of a file that still exists, following the FAT.
    fn chain(&self, start: u32, max: usize) -> Vec<u32> {
        let mut out = Vec::new();
        let mut c = start;
        let mut seen = HashSet::new();
        while self.valid(c) && seen.insert(c) && out.len() < max {
            out.push(c);
            let next = self.fat[c as usize];
            if self.is_end(next) {
                break;
            }
            c = next;
        }
        out
    }

    fn read_chain(&self, dev: &RawDevice, start: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut c = start;
        let mut seen = HashSet::new();
        while self.valid(c) && seen.insert(c) && out.len() < MAX_DIR_BYTES {
            match dev.read_vec(self.offset(c), self.cluster_size as usize) {
                Ok(b) => out.extend(b),
                Err(_) => break,
            }
            let next = self.fat[c as usize];
            if self.is_end(next) {
                break;
            }
            c = next;
        }
        out
    }

    /// A deleted folder's chain is gone: read its first cluster, and the free
    /// clusters right after it while the listing continues.
    fn read_deleted_dir(&self, dev: &RawDevice, start: u32) -> Option<Vec<u8>> {
        let first = dev
            .read_vec(self.offset(start), self.cluster_size as usize)
            .ok()?;
        // Every folder starts with its "." entry.
        if first.len() < 64 || &first[0..11] != b".          " || first[11] & 0x10 == 0 {
            return None;
        }
        let mut out = first;
        let mut c = start;
        while out.len() < 32 * self.cluster_size as usize {
            if out.chunks_exact(32).any(|e| e[0] == 0) {
                break;
            }
            c += 1;
            if !self.valid(c) || self.fat[c as usize] != 0 {
                break;
            }
            match dev.read_vec(self.offset(c), self.cluster_size as usize) {
                Ok(b) => out.extend(b),
                Err(_) => break,
            }
        }
        Some(out)
    }

    pub fn walk(&self, ctx: &mut WalkCtx) {
        let dev = ctx.dev;
        let root = if self.kind == Kind::Fat32 {
            DirSrc::Chain(self.root_cluster)
        } else {
            DirSrc::FixedRoot
        };
        // Folders that still exist are read before deleted ones, so a deleted
        // entry left behind by a moved folder is skipped and the folder is read
        // where it lives now.
        let mut live: Vec<(DirSrc, String)> = vec![(root, String::new())];
        let mut gone: Vec<(u32, String)> = Vec::new();
        let mut seen: HashSet<u32> = HashSet::new();
        seen.insert(self.root_cluster);
        let mut hits = Hits::default();
        let mut done = 0usize;

        loop {
            let (src, path, in_deleted) = if let Some((src, path)) = live.pop() {
                (src, path, false)
            } else if let Some((c, path)) = gone.pop() {
                if !seen.insert(c) {
                    continue;
                }
                (DirSrc::Deleted(c), path, true)
            } else {
                break;
            };
            (ctx.wait_if_paused)();
            if (ctx.cancelled)() {
                break;
            }
            let data = match src {
                DirSrc::FixedRoot => dev
                    .read_vec(self.root_off, self.root_len as usize)
                    .unwrap_or_default(),
                DirSrc::Chain(c) => self.read_chain(dev, c),
                DirSrc::Deleted(c) => match self.read_deleted_dir(dev, c) {
                    Some(d) => d,
                    None => continue,
                },
            };
            done += 1;
            (ctx.progress)(done as f64 / (done + live.len() + gone.len()) as f64);

            for e in parse_dir(&data, self.kind == Kind::Fat32) {
                let deleted = e.deleted || in_deleted;
                let full = format!("{path}/{}", e.name);
                if e.is_dir {
                    if skip_dir(&e.name) || !self.valid(e.start) {
                        continue;
                    }
                    if deleted {
                        gone.push((e.start, full));
                    } else if seen.insert(e.start) {
                        live.push((DirSrc::Chain(e.start), full));
                    }
                    continue;
                }
                if e.size == 0 || !self.valid(e.start) {
                    continue;
                }
                let size = e.size as u64;
                if !deleted {
                    let n = size.div_ceil(self.cluster_size) as usize;
                    let chain = self.chain(e.start, n);
                    let runs =
                        runs_from_clusters(&chain, self.cluster_size, size, |c| self.offset(c));
                    let hit = FsHit {
                        chance: Chance::Excellent,
                        dir: display_dir(&path),
                        name: e.name,
                        size,
                        modified: e.modified,
                        runs,
                        in_trash: false,
                    };
                    hits.live(ctx, e.start, &path, hit);
                    continue;
                }
                if skip_file(&e.name) {
                    continue;
                }
                if !under_prefix(&full, ctx.prefix) {
                    continue;
                }
                let n = size.div_ceil(self.cluster_size);
                let last = e.start as u64 + n - 1;
                if last > self.max_cluster as u64 {
                    continue;
                }
                let clusters: Vec<u32> = (e.start..=last as u32).collect();
                let overwritten = clusters.iter().any(|&c| self.fat[c as usize] != 0);
                let runs =
                    runs_from_clusters(&clusters, self.cluster_size, size, |c| self.offset(c));
                let hit = FsHit {
                    chance: chance_for(dev, &e.name, runs[0].0, overwritten),
                    dir: display_dir(&path),
                    name: e.name,
                    size,
                    modified: e.modified,
                    runs,
                    in_trash: false,
                };
                hits.deleted(e.start, hit);
            }
        }
        hits.finish(ctx);
    }
}

fn checksum(sfn: &[u8; 11]) -> u8 {
    sfn.iter().fold(0u8, |sum, &b| {
        ((sum & 1) << 7).wrapping_add(sum >> 1).wrapping_add(b)
    })
}

fn dos_time(date: u16, time: u16) -> Option<String> {
    if date == 0 {
        return None;
    }
    iso_local(
        1980 + (date >> 9) as i32,
        ((date >> 5) & 0xF) as u32,
        (date & 0x1F) as u32,
        (time >> 11) as u32,
        ((time >> 5) & 0x3F) as u32,
        ((time & 0x1F) * 2) as u32,
    )
}

fn short_name(sfn: &[u8; 11], case_flags: u8, deleted: bool) -> String {
    let conv = |bytes: &[u8], lower: bool| -> String {
        bytes
            .iter()
            .map(|&b| match b {
                0x21..=0x7E => {
                    let c = b as char;
                    if lower { c.to_ascii_lowercase() } else { c }
                }
                0x20 => ' ',
                _ => '_',
            })
            .collect::<String>()
            .trim_end()
            .to_string()
    };
    let mut base = conv(&sfn[0..8], case_flags & 0x08 != 0);
    if deleted && sfn[0] == 0xE5 {
        base.replace_range(0..base.chars().next().map_or(0, |c| c.len_utf8()), "_");
    }
    let ext = conv(&sfn[8..11], case_flags & 0x10 != 0);
    if ext.is_empty() {
        base
    } else {
        format!("{base}.{ext}")
    }
}

/// Joins long-name parts if they belong to this short entry.
fn long_name(parts: &[(Vec<u16>, u8, bool)], sfn: &[u8; 11], deleted: bool) -> Option<String> {
    if parts.is_empty() || parts.len() > 20 || parts.iter().any(|p| p.2 != deleted) {
        return None;
    }
    let ck = parts[0].1;
    if parts.iter().any(|p| p.1 != ck) {
        return None;
    }
    if deleted {
        // The first byte was overwritten with 0xE5: accept if some original byte fits the checksum.
        let mut t = *sfn;
        let fits = (0x20u8..=0x7E).any(|c| {
            t[0] = c;
            checksum(&t) == ck
        });
        if !fits {
            return None;
        }
    } else if checksum(sfn) != ck {
        return None;
    }
    // Parts are stored last-first.
    let mut units: Vec<u16> = parts
        .iter()
        .rev()
        .flat_map(|p| p.0.iter().copied())
        .collect();
    if let Some(end) = units.iter().position(|&u| u == 0) {
        units.truncate(end);
    }
    units.retain(|&u| u != 0xFFFF);
    let s = String::from_utf16_lossy(&units);
    (!s.is_empty()).then_some(s)
}

fn parse_dir(data: &[u8], fat32: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut lfn: Vec<(Vec<u16>, u8, bool)> = Vec::new();
    for e in data.chunks_exact(32) {
        let b0 = e[0];
        if b0 == 0 {
            break;
        }
        let attr = e[11];
        if attr & 0x3F == 0x0F {
            let mut chars = Vec::with_capacity(13);
            for (at, n) in [(1usize, 5usize), (14, 6), (28, 2)] {
                for i in 0..n {
                    chars.push(le16(e, at + 2 * i));
                }
            }
            lfn.push((chars, e[13], b0 == 0xE5));
            continue;
        }
        let parts = std::mem::take(&mut lfn);
        if attr & 0x08 != 0 {
            continue; // volume label
        }
        let deleted = b0 == 0xE5;
        let mut sfn: [u8; 11] = e[0..11].try_into().unwrap();
        if sfn[0] == 0x05 {
            sfn[0] = 0xE5; // 0x05 stands for a real 0xE5 first character
        }
        let name =
            long_name(&parts, &sfn, deleted).unwrap_or_else(|| short_name(&sfn, e[12], deleted));
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let hi = if fat32 { le16(e, 20) as u32 } else { 0 };
        out.push(Entry {
            name,
            is_dir: attr & 0x10 != 0,
            start: (hi << 16) | le16(e, 26) as u32,
            size: le32(e, 28),
            modified: dos_time(le16(e, 24), le16(e, 22)),
            deleted,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sfn(s: &[u8; 11]) -> [u8; 11] {
        *s
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name(&sfn(b"IMG_0001JPG"), 0, false), "IMG_0001.JPG");
        assert_eq!(short_name(&sfn(b"\xE5MG_0001JPG"), 0, true), "_MG_0001.JPG");
        assert_eq!(short_name(&sfn(b"README  TXT"), 0x18, false), "readme.txt");
    }

    #[test]
    fn deleted_long_name_is_recovered() {
        let mut short = *b"WEDDIN~1JPG";
        let ck = checksum(&short);
        let name: Vec<u16> = "Wedding photo.jpg".encode_utf16().collect();
        // Split into 13-char parts, stored last-first, then mark deleted.
        let mut parts = Vec::new();
        for chunk in name.chunks(13) {
            let mut c = chunk.to_vec();
            if c.len() < 13 {
                c.push(0);
                c.resize(13, 0xFFFF);
            }
            parts.push((c, ck, true));
        }
        parts.reverse();
        short[0] = 0xE5;
        assert_eq!(
            long_name(&parts, &short, true).as_deref(),
            Some("Wedding photo.jpg")
        );
    }

    #[test]
    fn dos_dates() {
        // 2026-11-02 14:30:10
        let date = ((2026 - 1980) << 9) | (11 << 5) | 2;
        let time = (14 << 11) | (30 << 5) | 5;
        assert_eq!(dos_time(date, time).as_deref(), Some("2026-11-02T14:30:10"));
    }
}
