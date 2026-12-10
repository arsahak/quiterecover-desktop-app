//! Fake-capacity USB sticks report more space than their memory chip has.
//! Most of them send reads past the real size back to the start, so the drive
//! seems to repeat itself. This finds that real size by reading only: several
//! different sectors near the start must come back, byte for byte, exactly
//! `size` bytes further on.

use std::collections::HashSet;

use crate::device::RawDevice;

const SECTOR: usize = 512;
/// Sample sectors are taken from this much of the drive's start.
const SAMPLE_AREA: usize = 8 * 1024 * 1024;
const SAMPLES: usize = 8;
/// Fewer distinct sectors than this (a nearly blank drive) prove nothing.
const MIN_SAMPLES: usize = 4;
/// No stick is really smaller than this.
const MIN_REAL: u64 = 64 * 1024 * 1024;

/// The drive's real size, if it repeats itself after that many bytes.
pub fn wraps_at(dev: &RawDevice) -> Option<u64> {
    let size = dev.size();
    let head = dev.read_vec(0, SAMPLE_AREA.min(size as usize / 2)).ok()?;
    let samples = pick_samples(&head);
    if samples.len() < MIN_SAMPLES {
        return None;
    }
    let mut real = MIN_REAL;
    while real < size {
        let repeats = samples.iter().all(|&(off, data)| {
            off + real + SECTOR as u64 <= size
                && dev
                    .read_vec(off + real, SECTOR)
                    .is_ok_and(|again| again == data)
        });
        if repeats {
            return Some(real);
        }
        real *= 2;
    }
    None
}

/// Sectors spread over `head` that hold data and differ from each other.
fn pick_samples(head: &[u8]) -> Vec<(u64, &[u8])> {
    let sectors = head.len() / SECTOR;
    let per = (sectors / SAMPLES).max(1);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for slice in 0..SAMPLES {
        let found = (slice * per..((slice + 1) * per).min(sectors)).find_map(|i| {
            let s = &head[i * SECTOR..(i + 1) * SECTOR];
            // A sector of one repeated byte (blank, or filler) could match by chance.
            let varied = s.iter().any(|&b| b != s[0]);
            (varied && seen.insert(s)).then_some(((i * SECTOR) as u64, s))
        });
        out.extend(found);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(test: &str, bytes: &[u8]) -> (std::path::PathBuf, RawDevice) {
        let path = std::env::temp_dir().join(format!("qr-cap-{test}-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let dev = RawDevice::open(&path, None).unwrap();
        (path, dev)
    }

    /// Bytes that differ from sector to sector.
    fn varied(len: usize, seed: u32) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2_654_435_761).max(1);
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    #[test]
    fn finds_a_drive_that_repeats() {
        // 64 MiB of real data, then the same again: reports 128 MiB.
        let real = varied(MIN_REAL as usize, 7);
        let mut all = real.clone();
        all.extend(&real);
        let (path, dev) = image("wrap", &all);
        assert_eq!(wraps_at(&dev), Some(MIN_REAL));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_normal_drive_does_not_repeat() {
        let (path, dev) = image("normal", &varied(2 * MIN_REAL as usize, 9));
        assert_eq!(wraps_at(&dev), None);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_blank_drive_proves_nothing() {
        let (path, dev) = image("blank", &vec![0u8; 2 * MIN_REAL as usize]);
        assert_eq!(wraps_at(&dev), None);
        std::fs::remove_file(path).ok();
    }
}
