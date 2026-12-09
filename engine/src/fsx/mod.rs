//! Quick scan: reads a drive's file system directly and lists deleted entries,
//! which still carry the file's name, folder, size and date.
//! Supported: FAT12/16/32 and exFAT (USB sticks, SD cards, many external drives).

mod exfat;
mod fat;

use std::collections::HashSet;

use crate::device::RawDevice;
use crate::model::Chance;
use crate::util::{ext_of, signature_matches};

/// `(device offset, length)` pieces of a file, in order.
pub type Runs = [(u64, u64)];

/// A deleted file found in the file system, or a file still in the drive's Trash.
#[derive(Debug, Clone)]
pub struct FsHit {
    pub name: String,
    /// Display folder, e.g. `/DCIM/100CANON` or `Trash`.
    pub dir: String,
    pub size: u64,
    pub modified: Option<String>,
    /// `(device offset, length)` pieces of the file, in order.
    pub runs: Vec<(u64, u64)>,
    pub chance: Chance,
    /// Still in the drive's Trash folder (`.Trashes`), so fully intact.
    pub in_trash: bool,
}

pub struct WalkCtx<'a> {
    pub dev: &'a RawDevice,
    /// Only report files under this folder (relative to the volume, e.g. `/DCIM`).
    pub prefix: Option<&'a str>,
    pub cancelled: &'a dyn Fn() -> bool,
    pub wait_if_paused: &'a dyn Fn(),
    pub progress: &'a mut dyn FnMut(f64),
    pub out: &'a mut dyn FnMut(FsHit),
    /// Called with the location of every file that still exists, so the deep
    /// scan doesn't list files that were never deleted.
    pub in_use: &'a mut dyn FnMut(&Runs),
}

/// Returns the file system's name, or `None` if it isn't one we can read.
pub fn walk(ctx: &mut WalkCtx) -> Option<&'static str> {
    if let Some(fs) = exfat::ExFat::open(ctx.dev) {
        fs.walk(ctx);
        return Some("exFAT");
    }
    if let Some(fs) = fat::Fat::open(ctx.dev) {
        fs.walk(ctx);
        return Some("FAT");
    }
    None
}

/// What one walk finds. Files in the drive's Trash are reported at once. Deleted
/// entries wait until the walk ends, so that the leftovers of files that were only
/// moved or renamed (Finder's "Move to Trash" leaves one behind) can be dropped:
/// those have the same first cluster and size as a file that still exists.
#[derive(Default)]
struct Hits {
    live: HashSet<(u32, u64)>,
    deleted: Vec<((u32, u64), FsHit)>,
}

impl Hits {
    /// A file that still exists. Reported if it sits in the Trash, otherwise only
    /// marked as in use for the deep scan.
    fn live(&mut self, ctx: &mut WalkCtx, start: u32, path: &str, hit: FsHit) {
        self.live.insert((start, hit.size));
        let full = format!("{path}/{}", hit.name);
        if in_trash_folder(path) && !skip_file(&hit.name) && under_prefix(&full, ctx.prefix) {
            (ctx.out)(FsHit {
                chance: Chance::Excellent,
                in_trash: true,
                ..hit
            });
        } else {
            (ctx.in_use)(&hit.runs);
        }
    }

    fn deleted(&mut self, start: u32, hit: FsHit) {
        self.deleted.push(((start, hit.size), hit));
    }

    fn finish(self, ctx: &mut WalkCtx) {
        for (key, hit) in self.deleted {
            if !self.live.contains(&key) {
                (ctx.out)(hit);
            }
        }
    }
}

/// The Trash folder macOS keeps on removable drives. (Windows' `$RECYCLE.BIN`
/// renames files, so it is read through the file system instead.)
fn in_trash_folder(path: &str) -> bool {
    path.split('/').find(|p| !p.is_empty()) == Some(".Trashes")
}

fn skip_dir(name: &str) -> bool {
    matches!(
        name,
        "System Volume Information"
            | ".Spotlight-V100"
            | ".fseventsd"
            | ".TemporaryItems"
            | ".DocumentRevisions-V100"
    )
}

fn skip_file(name: &str) -> bool {
    name.starts_with("._")
        || matches!(
            name,
            ".DS_Store" | "Thumbs.db" | "desktop.ini" | "IndexerVolumeGuid" | "WPSettings.dat"
        )
}

/// Shows the Trash folders that macOS and Windows keep on removable drives as "Trash".
fn display_dir(path: &str) -> String {
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    match parts.next() {
        None => "/".into(),
        Some(first) if first == ".Trashes" || first.eq_ignore_ascii_case("$RECYCLE.BIN") => {
            parts.next(); // the user id folder
            let rest: Vec<&str> = parts.collect();
            if rest.is_empty() {
                "Trash".into()
            } else {
                format!("Trash/{}", rest.join("/"))
            }
        }
        Some(_) => path.to_string(),
    }
}

fn under_prefix(full: &str, prefix: Option<&str>) -> bool {
    match prefix {
        None => true,
        Some(p) => {
            let f = full.to_lowercase();
            let p = p.trim_end_matches('/').to_lowercase();
            p.is_empty() || f == p || f.starts_with(&format!("{p}/"))
        }
    }
}

/// Estimates how well a deleted file will come back.
fn chance_for(dev: &RawDevice, name: &str, first_offset: u64, overwritten: bool) -> Chance {
    if overwritten {
        return Chance::Poor;
    }
    let head = dev.read_vec(first_offset, 16).unwrap_or_default();
    match signature_matches(&ext_of(name), &head) {
        Some(true) => Chance::Excellent,
        Some(false) => Chance::Poor,
        None if head.iter().all(|b| *b == 0) => Chance::Poor,
        None => Chance::Good,
    }
}

/// Turns a list of clusters into `(offset, length)` runs covering `size` bytes.
fn runs_from_clusters(
    clusters: &[u32],
    cluster_size: u64,
    size: u64,
    offset_of: impl Fn(u32) -> u64,
) -> Vec<(u64, u64)> {
    let mut runs: Vec<(u64, u64)> = Vec::new();
    let mut left = size;
    for &c in clusters {
        if left == 0 {
            break;
        }
        let len = left.min(cluster_size);
        let off = offset_of(c);
        match runs.last_mut() {
            Some((o, l)) if *o + *l == off => *l += len,
            _ => runs.push((off, len)),
        }
        left -= len;
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_paths_are_friendly() {
        assert_eq!(display_dir("/.Trashes/501"), "Trash");
        assert_eq!(display_dir("/.Trashes/501/Old"), "Trash/Old");
        assert_eq!(display_dir("/DCIM/100CANON"), "/DCIM/100CANON");
        assert_eq!(display_dir(""), "/");
    }

    #[test]
    fn merges_contiguous_clusters() {
        let r = runs_from_clusters(&[5, 6, 7, 10], 100, 350, |c| c as u64 * 100);
        assert_eq!(r, vec![(500, 300), (1000, 50)]);
    }

    #[test]
    fn prefix_filter() {
        assert!(under_prefix("/DCIM/100/a.jpg", Some("/dcim")));
        assert!(!under_prefix("/DCIMX/a.jpg", Some("/DCIM")));
        assert!(under_prefix("/a.jpg", Some("/")));
    }
}
