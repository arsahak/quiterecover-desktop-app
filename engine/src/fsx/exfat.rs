//! exFAT (most SD cards over 32 GB, many USB drives).
//!
//! Deleting a file clears the "in use" bit of its directory entries and its
//! bits in the allocation bitmap. Name, size, dates and first cluster stay.
//! Files written in one piece are flagged "NoFatChain", so their location is
//! known exactly.

use std::collections::HashSet;

use super::{
    FsHit, Hits, WalkCtx, chance_for, display_dir, runs_from_clusters, skip_dir, skip_file,
    under_prefix,
};
use crate::device::RawDevice;
use crate::model::Chance;
use crate::util::{iso_local, le16, le32, le64};

pub struct ExFat {
    cluster_size: u64,
    heap: u64,
    count: u32,
    fat: Vec<u32>,
    bitmap: Vec<u8>,
    root: u32,
}

struct Entry {
    name: String,
    is_dir: bool,
    first: u32,
    size: u64,
    contiguous: bool,
    modified: Option<String>,
    deleted: bool,
}

struct Dir {
    first: u32,
    len: u64,
    contiguous: bool,
    deleted: bool,
}

const MAX_DIR_BYTES: u64 = 64 * 1024 * 1024;

impl ExFat {
    pub fn open(dev: &RawDevice) -> Option<Self> {
        let bs = dev.read_vec(0, 512).ok()?;
        if bs.len() < 512 || &bs[3..11] != b"EXFAT   " || bs[510] != 0x55 || bs[511] != 0xAA {
            return None;
        }
        let bps_shift = bs[108] as u32;
        let spc_shift = bs[109] as u32;
        if !(9..=12).contains(&bps_shift) || bps_shift + spc_shift > 25 {
            return None;
        }
        let bps = 1u64 << bps_shift;
        let fat_off = le32(&bs, 80) as u64 * bps;
        let fat_len = le32(&bs, 84) as u64 * bps;
        let heap = le32(&bs, 88) as u64 * bps;
        let count = le32(&bs, 92);
        let root = le32(&bs, 96);
        if count == 0 || heap == 0 || fat_off == 0 {
            return None;
        }
        let need = ((count as u64 + 2) * 4).min(fat_len) as usize;
        let raw = dev.read_vec(fat_off, need).ok()?;
        let fat = raw.chunks_exact(4).map(|c| le32(c, 0)).collect();

        let mut fs = Self {
            cluster_size: bps << spc_shift,
            heap,
            count,
            fat,
            bitmap: Vec::new(),
            root,
        };
        if !fs.valid(root) {
            return None;
        }
        // The allocation bitmap is described by an entry (type 0x81) in the root folder.
        let root_data = fs.read_chain(dev, root, MAX_DIR_BYTES);
        let bm = root_data.chunks_exact(32).find(|e| e[0] == 0x81)?;
        let (bm_first, bm_len) = (le32(bm, 20), le64(bm, 24));
        fs.bitmap = fs.read_chain(dev, bm_first, bm_len.min(64 * 1024 * 1024));
        Some(fs)
    }

    fn valid(&self, c: u32) -> bool {
        c >= 2 && c <= self.count + 1
    }

    fn offset(&self, c: u32) -> u64 {
        self.heap + (c as u64 - 2) * self.cluster_size
    }

    fn allocated(&self, c: u32) -> bool {
        let i = (c - 2) as usize;
        self.bitmap
            .get(i / 8)
            .is_some_and(|b| b >> (i % 8) & 1 == 1)
    }

    fn chain(&self, start: u32, max: usize) -> Vec<u32> {
        let mut out = Vec::new();
        let mut c = start;
        let mut seen = HashSet::new();
        while self.valid(c) && seen.insert(c) && out.len() < max {
            out.push(c);
            c = self.fat.get(c as usize).copied().unwrap_or(0);
        }
        out
    }

    fn read_clusters(&self, dev: &RawDevice, clusters: &[u32], len: u64) -> Vec<u8> {
        let mut out = Vec::new();
        for (off, l) in runs_from_clusters(clusters, self.cluster_size, len, |c| self.offset(c)) {
            match dev.read_vec(off, l as usize) {
                Ok(b) => out.extend(b),
                Err(_) => break,
            }
        }
        out
    }

    fn read_chain(&self, dev: &RawDevice, start: u32, max_len: u64) -> Vec<u8> {
        let max = max_len.div_ceil(self.cluster_size) as usize;
        let clusters = self.chain(start, max.max(1));
        self.read_clusters(
            dev,
            &clusters,
            max_len.min(clusters.len() as u64 * self.cluster_size),
        )
    }

    /// The clusters of an entry: contiguous, or the FAT chain if it is still intact.
    fn clusters_of(
        &self,
        first: u32,
        len: u64,
        contiguous: bool,
        deleted: bool,
    ) -> Option<Vec<u32>> {
        let n = len.div_ceil(self.cluster_size).max(1);
        if first as u64 + n - 1 > self.count as u64 + 1 {
            return None;
        }
        let straight: Vec<u32> = (first..first + n as u32).collect();
        if contiguous {
            return Some(straight);
        }
        let chain = self.chain(first, n as usize + 1);
        if chain.len() as u64 == n && (!deleted || chain.iter().all(|&c| !self.allocated(c))) {
            Some(chain)
        } else {
            Some(straight)
        }
    }

    pub fn walk(&self, ctx: &mut WalkCtx) {
        let dev = ctx.dev;
        let root = Dir {
            first: self.root,
            len: MAX_DIR_BYTES,
            contiguous: false,
            deleted: false,
        };
        // Folders that still exist are read before deleted ones, so a deleted
        // entry left behind by a moved folder is skipped and the folder is read
        // where it lives now.
        let mut live: Vec<(Dir, String)> = vec![(root, String::new())];
        let mut gone: Vec<(Dir, String)> = Vec::new();
        let mut seen: HashSet<u32> = HashSet::from([self.root]);
        let mut hits = Hits::default();
        let mut done = 0usize;

        loop {
            let (dir, path) = if let Some(next) = live.pop() {
                next
            } else if let Some(next) = gone.pop() {
                if !seen.insert(next.0.first) {
                    continue;
                }
                next
            } else {
                break;
            };
            (ctx.wait_if_paused)();
            if (ctx.cancelled)() {
                break;
            }
            let in_deleted = dir.deleted;
            let data = if dir.first == self.root {
                self.read_chain(dev, dir.first, MAX_DIR_BYTES)
            } else {
                let len = dir.len.min(MAX_DIR_BYTES);
                match self.clusters_of(dir.first, len, dir.contiguous, dir.deleted) {
                    Some(c) => self.read_clusters(dev, &c, len),
                    None => continue,
                }
            };
            done += 1;
            (ctx.progress)(done as f64 / (done + live.len() + gone.len()) as f64);

            for e in parse_dir(&data) {
                let deleted = e.deleted || in_deleted;
                let full = format!("{path}/{}", e.name);
                if e.is_dir {
                    if skip_dir(&e.name) || !self.valid(e.first) || e.size == 0 {
                        continue;
                    }
                    let d = Dir {
                        first: e.first,
                        len: e.size,
                        contiguous: e.contiguous,
                        deleted,
                    };
                    if deleted {
                        gone.push((d, full));
                    } else if seen.insert(e.first) {
                        live.push((d, full));
                    }
                    continue;
                }
                if e.size == 0 || !self.valid(e.first) {
                    continue;
                }
                if !deleted {
                    if let Some(c) = self.clusters_of(e.first, e.size, e.contiguous, false) {
                        let runs =
                            runs_from_clusters(&c, self.cluster_size, e.size, |c| self.offset(c));
                        let hit = FsHit {
                            chance: Chance::Excellent,
                            dir: display_dir(&path),
                            name: e.name,
                            size: e.size,
                            modified: e.modified,
                            runs,
                            in_trash: false,
                        };
                        hits.live(ctx, e.first, &path, hit);
                    }
                    continue;
                }
                if skip_file(&e.name) {
                    continue;
                }
                if !under_prefix(&full, ctx.prefix) {
                    continue;
                }
                let Some(clusters) = self.clusters_of(e.first, e.size, e.contiguous, true) else {
                    continue;
                };
                let overwritten = clusters.iter().any(|&c| self.allocated(c));
                let runs =
                    runs_from_clusters(&clusters, self.cluster_size, e.size, |c| self.offset(c));
                let hit = FsHit {
                    chance: chance_for(dev, &e.name, runs[0].0, overwritten),
                    dir: display_dir(&path),
                    name: e.name,
                    size: e.size,
                    modified: e.modified,
                    runs,
                    in_trash: false,
                };
                hits.deleted(e.first, hit);
            }
        }
        hits.finish(ctx);
    }
}

/// exFAT stores local time plus, when bit 7 is set, the offset from UTC in
/// 15-minute steps. With an offset the result is UTC (ends in `Z`).
fn timestamp(v: u32, utc_offset: u8) -> Option<String> {
    if v == 0 {
        return None;
    }
    let local = iso_local(
        1980 + (v >> 25) as i32,
        (v >> 21) & 0xF,
        (v >> 16) & 0x1F,
        (v >> 11) & 0x1F,
        (v >> 5) & 0x3F,
        (v & 0x1F) * 2,
    )?;
    if utc_offset & 0x80 == 0 {
        return Some(local);
    }
    let steps = (utc_offset & 0x7F) as i64;
    let steps = if steps & 0x40 != 0 {
        steps - 128
    } else {
        steps
    };
    let naive = chrono::NaiveDateTime::parse_from_str(&local, "%Y-%m-%dT%H:%M:%S").ok()?;
    let utc = naive - chrono::Duration::minutes(steps * 15);
    Some(utc.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

fn parse_dir(data: &[u8]) -> Vec<Entry> {
    let n = data.len() / 32;
    let entry = |i: usize| &data[i * 32..i * 32 + 32];
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let e = entry(i);
        let t = e[0];
        if t == 0 {
            break;
        }
        // 0x85 = file (in use), 0x05 = deleted file.
        if t & 0x7F != 0x05 {
            i += 1;
            continue;
        }
        let deleted = t & 0x80 == 0;
        let secondary = e[1] as usize;
        let same_state = |b: u8| (b & 0x80 == 0) == deleted;
        if !(2..=18).contains(&secondary) || i + secondary >= n {
            i += 1;
            continue;
        }
        let s = entry(i + 1);
        if s[0] & 0x7F != 0x40 || !same_state(s[0]) {
            i += 1;
            continue;
        }
        let name_len = s[3] as usize;
        let mut units: Vec<u16> = Vec::with_capacity(secondary * 15);
        for k in 2..=secondary {
            let ne = entry(i + k);
            if ne[0] & 0x7F != 0x41 || !same_state(ne[0]) {
                break;
            }
            units.extend((0..15).map(|j| le16(ne, 2 + 2 * j)));
        }
        units.truncate(name_len);
        let name = String::from_utf16_lossy(&units);
        if !name.is_empty() {
            out.push(Entry {
                name,
                is_dir: le16(e, 4) & 0x10 != 0,
                first: le32(s, 20),
                size: le64(s, 24),
                contiguous: s[1] & 0x02 != 0,
                modified: timestamp(le32(e, 12), e[23]),
                deleted,
            });
        }
        i += 1 + secondary;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_set(name: &str, deleted: bool, first: u32, size: u64) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let name_entries = units.len().div_ceil(15);
        let flag = if deleted { 0 } else { 0x80 };
        let mut v = vec![0u8; 32 * (2 + name_entries)];
        v[0] = 0x05 | flag;
        v[1] = (1 + name_entries) as u8;
        v[32] = 0x40 | flag;
        v[33] = 0x03; // allocation possible + no FAT chain
        v[35] = units.len() as u8;
        v[52..56].copy_from_slice(&first.to_le_bytes());
        v[56..64].copy_from_slice(&size.to_le_bytes());
        for (k, chunk) in units.chunks(15).enumerate() {
            let base = 64 + 32 * k;
            v[base] = 0x41 | flag;
            for (j, u) in chunk.iter().enumerate() {
                v[base + 2 + 2 * j..base + 4 + 2 * j].copy_from_slice(&u.to_le_bytes());
            }
        }
        v
    }

    #[test]
    fn finds_deleted_and_live_entries() {
        let mut d = file_set("A very long file name.mp4", true, 10, 5000);
        d.extend(file_set("keep.txt", false, 20, 10));
        let e = parse_dir(&d);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].name, "A very long file name.mp4");
        assert!(e[0].deleted && e[0].contiguous);
        assert_eq!((e[0].first, e[0].size), (10, 5000));
        assert_eq!(e[1].name, "keep.txt");
        assert!(!e[1].deleted);
    }

    #[test]
    fn timestamps_with_utc_offset() {
        // 2026-12-09 09:23:28 stored with offset byte 0xE8 (-6 h) is 15:23:28 UTC.
        assert_eq!(
            timestamp(0x5d89_4aee, 0xE8).as_deref(),
            Some("2026-12-09T15:23:28Z")
        );
        assert_eq!(
            timestamp(0x5d89_4aee, 0).as_deref(),
            Some("2026-12-09T09:23:28")
        );
    }
}
