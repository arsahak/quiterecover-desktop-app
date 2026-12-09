//! Files still in the Trash (macOS) or Recycle Bin (Windows).
//! These are intact copies, so their chance is always excellent.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::drives::DriveInfo;
use crate::model::{Category, Chance, DataSource, Found, FoundFile, FoundVia, Warning};
use crate::util::{ext_of, is_previewable, iso_from_system};

#[derive(Debug, Clone)]
pub struct TrashRoot {
    pub dir: PathBuf,
    /// Root of the volume the Trash belongs to; Finder stores original folders relative to it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub volume_root: PathBuf,
}

pub fn roots_for(drive: &DriveInfo) -> Vec<TrashRoot> {
    platform_roots(&drive.mount)
}

/// Keeps a found file only when its original location is inside `filter`.
pub struct Filter<'a> {
    pub folder: Option<&'a Path>,
}

impl Filter<'_> {
    fn accepts(&self, original: Option<&Path>) -> bool {
        match (self.folder, original) {
            (None, _) => true,
            (Some(f), Some(o)) => path_under(o, f),
            (Some(_), None) => false,
        }
    }
}

pub fn path_under(child: &Path, parent: &Path) -> bool {
    let c = child.to_string_lossy().to_lowercase().replace('\\', "/");
    let p = parent.to_string_lossy().to_lowercase().replace('\\', "/");
    let p = p.trim_end_matches('/');
    c == p || c.starts_with(&format!("{p}/"))
}

pub fn scan(
    root: &TrashRoot,
    filter: &Filter,
    cancelled: &dyn Fn() -> bool,
    out: &mut dyn FnMut(Found),
) -> Result<(), Warning> {
    platform_scan(root, filter, cancelled, out)
}

fn permission_warning(dir: &Path) -> Warning {
    if cfg!(target_os = "macos") {
        Warning::new(
            "full_disk_access",
            "QuiteRecover can't open the Trash. Allow Full Disk Access in System Settings › Privacy & Security, then scan again.",
        )
    } else {
        Warning::new(
            "permission_denied",
            format!(
                "QuiteRecover can't open {}. Run it as administrator to include it.",
                dir.display()
            ),
        )
    }
}

fn read_dir_checked(dir: &Path) -> Result<Option<fs::ReadDir>, Warning> {
    match fs::read_dir(dir) {
        Ok(rd) => Ok(Some(rd)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(1) => {
            Err(permission_warning(dir))
        }
        Err(_) => Ok(None),
    }
}

fn is_junk(name: &str) -> bool {
    name == ".DS_Store" || name == ".localized" || name.starts_with("._") || name == "desktop.ini"
}

fn make_found(name: String, display_dir: String, path: PathBuf, meta: &fs::Metadata) -> Found {
    let size = meta.len();
    Found {
        file: FoundFile {
            id: String::new(),
            category: Category::from_ext(&ext_of(&name)),
            previewable: is_previewable(&name, size),
            name,
            size,
            modified: meta.modified().ok().map(iso_from_system),
            path: Some(display_dir),
            chance: Chance::Excellent,
            found_via: FoundVia::Trash,
        },
        source: DataSource::Path(path),
    }
}

/// Emits every file inside a trashed folder.
fn walk_folder(
    dir: &Path,
    display: &str,
    cancelled: &dyn Fn() -> bool,
    out: &mut dyn FnMut(Found),
    depth: usize,
) {
    if depth > 64 || cancelled() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_junk(&name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            walk_folder(
                &entry.path(),
                &format!("{display}/{name}"),
                cancelled,
                out,
                depth + 1,
            );
        } else if meta.is_file() {
            out(make_found(name, display.to_string(), entry.path(), &meta));
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_roots(mount: &Path) -> Vec<TrashRoot> {
    if mount == Path::new("/") {
        dirs::home_dir()
            .map(|h| TrashRoot {
                dir: h.join(".Trash"),
                volume_root: PathBuf::from("/"),
            })
            .into_iter()
            .collect()
    } else {
        // SAFETY: getuid never fails.
        let uid = unsafe { libc::getuid() };
        vec![TrashRoot {
            dir: mount.join(".Trashes").join(uid.to_string()),
            volume_root: mount.to_path_buf(),
        }]
    }
}

#[cfg(target_os = "macos")]
fn platform_scan(
    root: &TrashRoot,
    filter: &Filter,
    cancelled: &dyn Fn() -> bool,
    out: &mut dyn FnMut(Found),
) -> Result<(), Warning> {
    let Some(rd) = read_dir_checked(&root.dir)? else {
        return Ok(());
    };
    let put_back = fs::read(root.dir.join(".DS_Store"))
        .ok()
        .and_then(|d| crate::dsstore::parse(&d))
        .unwrap_or_default();

    for entry in rd.flatten() {
        if cancelled() {
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_junk(&name) {
            continue;
        }
        let pb = put_back.get(&name);
        let original_name = pb
            .and_then(|p| p.name.clone())
            .unwrap_or_else(|| name.clone());
        let original_folder = pb
            .and_then(|p| p.folder.as_deref())
            .map(|f| root.volume_root.join(f.trim_end_matches('/')));
        let original = original_folder.as_ref().map(|f| f.join(&original_name));
        if !filter.accepts(original.as_deref()) {
            continue;
        }
        let display = original_folder
            .map(|f| f.display().to_string())
            .unwrap_or_else(|| "Trash".to_string());
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            walk_folder(
                &entry.path(),
                &format!("{display}/{original_name}"),
                cancelled,
                out,
                0,
            );
        } else if meta.is_file() {
            out(make_found(original_name, display, entry.path(), &meta));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn platform_roots(mount: &Path) -> Vec<TrashRoot> {
    vec![TrashRoot {
        dir: mount.join("$Recycle.Bin"),
        volume_root: mount.to_path_buf(),
    }]
}

/// Reads a Recycle Bin `$I` file: original size and full original path.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_recycle_info(data: &[u8]) -> Option<(u64, String)> {
    use crate::util::{le32, le64};
    if data.len() < 28 {
        return None;
    }
    let version = le64(data, 0);
    let size = le64(data, 8);
    let raw: &[u8] = match version {
        1 => data.get(24..24 + 520)?,
        2 => {
            let chars = le32(data, 24) as usize;
            data.get(28..28 + chars.checked_mul(2)?)?
        }
        _ => return None,
    };
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    let path = String::from_utf16(&units).ok()?;
    (!path.is_empty()).then_some((size, path))
}

#[cfg(windows)]
fn platform_scan(
    root: &TrashRoot,
    filter: &Filter,
    cancelled: &dyn Fn() -> bool,
    out: &mut dyn FnMut(Found),
) -> Result<(), Warning> {
    let Some(rd) = read_dir_checked(&root.dir)? else {
        return Ok(());
    };
    for sid in rd.flatten() {
        // Each user has a folder named after their SID; other users' folders are not
        // readable without admin rights, so those are skipped quietly.
        let Ok(Some(rd)) = read_dir_checked(&sid.path()) else {
            continue;
        };
        for entry in rd.flatten() {
            if cancelled() {
                return Ok(());
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(suffix) = name.strip_prefix("$I") else {
                continue;
            };
            let Some((_, original)) = fs::read(entry.path())
                .ok()
                .and_then(|d| parse_recycle_info(&d))
            else {
                continue;
            };
            let data_path = sid.path().join(format!("$R{suffix}"));
            let original = PathBuf::from(original);
            if !filter.accepts(Some(&original)) {
                continue;
            }
            let file_name = original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("$R{suffix}"));
            let folder = original
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "Recycle Bin".into());
            let Ok(meta) = fs::symlink_metadata(&data_path) else {
                continue;
            };
            if meta.is_dir() {
                walk_folder(
                    &data_path,
                    &format!("{folder}\\{file_name}"),
                    cancelled,
                    out,
                    0,
                );
            } else if meta.is_file() {
                out(make_found(file_name, folder, data_path, &meta));
            }
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_roots(_mount: &Path) -> Vec<TrashRoot> {
    Vec::new()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_scan(
    _root: &TrashRoot,
    _filter: &Filter,
    _cancelled: &dyn Fn() -> bool,
    _out: &mut dyn FnMut(Found),
) -> Result<(), Warning> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycle_bin_v2() {
        let path = "C:\\Users\\me\\Desktop\\a.jpg";
        let units: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let mut d = Vec::new();
        d.extend(2u64.to_le_bytes());
        d.extend(1234u64.to_le_bytes());
        d.extend(0u64.to_le_bytes());
        d.extend((units.len() as u32).to_le_bytes());
        for u in units {
            d.extend(u.to_le_bytes());
        }
        assert_eq!(parse_recycle_info(&d), Some((1234, path.to_string())));
    }

    #[test]
    fn folder_filter() {
        assert!(path_under(
            Path::new("/Users/a/Desktop/x.jpg"),
            Path::new("/Users/a/desktop")
        ));
        assert!(!path_under(
            Path::new("/Users/a/Desktop2/x.jpg"),
            Path::new("/Users/a/Desktop")
        ));
    }
}
