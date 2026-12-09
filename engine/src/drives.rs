//! Finds the drives the user can scan: internal disk, external disks, USB sticks, SD cards.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::device::{OpenError, RawDevice};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
// Windows can't tell external disks and SD cards apart from the drive letter alone.
#[cfg_attr(windows, allow(dead_code))]
pub enum DriveKind {
    Internal,
    External,
    Usb,
    Sd,
}

/// Can the engine read the raw drive (needed for quick scan of the file system and deep scan)?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RawAccess {
    /// Readable now.
    Ok,
    /// macOS asks for an administrator password when the scan starts.
    AskPassword,
    /// Windows: the app must run as administrator.
    NeedsAdmin,
    /// Not possible (e.g. the Mac's encrypted internal drive).
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsKind {
    Fat,
    ExFat,
    Ntfs,
    Apfs,
    Hfs,
    Other,
}

impl FsKind {
    /// File systems whose deleted entries the quick scan can read.
    pub fn quick_scan_supported(self) -> bool {
        matches!(self, FsKind::Fat | FsKind::ExFat)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub id: String,
    pub name: String,
    pub mount: String,
    pub kind: DriveKind,
    pub file_system: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub is_ssd: bool,
    pub raw_access: RawAccess,
    /// `full`: the quick scan reads the file system. `trashOnly`: it only checks the Trash.
    pub quick_scan: &'static str,
}

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub drive: Drive,
    pub mount: PathBuf,
    /// Raw device to read, e.g. `/dev/rdisk4s1` or `\\.\E:`.
    pub device: Option<PathBuf>,
    pub fs: FsKind,
}

impl DriveInfo {
    pub fn deep_scan_possible(&self) -> bool {
        self.device.is_some() && self.drive.raw_access != RawAccess::Unsupported
    }
}

pub fn list() -> Vec<DriveInfo> {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut out: Vec<DriveInfo> = Vec::new();
    for d in disks.iter() {
        let mount = d.mount_point().to_path_buf();
        let fs_raw = d.file_system().to_string_lossy().to_ascii_lowercase();
        if !is_user_volume(&mount, &fs_raw) || out.iter().any(|o| o.mount == mount) {
            continue;
        }
        let total = d.total_space();
        if total == 0 {
            continue;
        }
        let name = d.name().to_string_lossy().trim().to_string();
        let mut info = DriveInfo {
            drive: Drive {
                id: String::new(),
                name: if name.is_empty() {
                    mount.display().to_string()
                } else {
                    name
                },
                mount: mount.display().to_string(),
                kind: if d.is_removable() {
                    DriveKind::Usb
                } else {
                    DriveKind::Internal
                },
                file_system: fs_display(&fs_raw, None),
                total_bytes: total,
                used_bytes: total.saturating_sub(d.available_space()),
                is_ssd: matches!(d.kind(), sysinfo::DiskKind::SSD),
                raw_access: RawAccess::Unsupported,
                quick_scan: "trashOnly",
            },
            mount: mount.clone(),
            device: None,
            fs: fs_kind(&fs_raw),
        };
        platform::enrich(&mut info);
        finish(&mut info);
        out.push(info);
    }
    // Internal first, then external, USB, SD.
    out.sort_by_key(|i| (i.drive.kind as u8, i.drive.mount.clone()));
    out
}

pub fn find(id: &str) -> Option<DriveInfo> {
    list().into_iter().find(|d| d.drive.id == id)
}

/// The drive that holds `path` (longest matching mount point).
pub fn containing(path: &Path) -> Option<DriveInfo> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    list()
        .into_iter()
        .filter(|d| path.starts_with(&d.mount))
        .max_by_key(|d| d.mount.as_os_str().len())
}

fn finish(info: &mut DriveInfo) {
    if info.drive.id.is_empty() {
        info.drive.id = info
            .drive
            .mount
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
    }
    let internal_apfs = info.drive.kind == DriveKind::Internal && info.fs == FsKind::Apfs;
    info.drive.raw_access = match &info.device {
        _ if internal_apfs => RawAccess::Unsupported,
        None => RawAccess::Unsupported,
        Some(dev) => match RawDevice::probe(dev) {
            Ok(()) => RawAccess::Ok,
            Err(OpenError::PermissionDenied) if cfg!(target_os = "macos") => RawAccess::AskPassword,
            Err(OpenError::PermissionDenied) => RawAccess::NeedsAdmin,
            Err(_) => RawAccess::Unsupported,
        },
    };
    info.drive.quick_scan = if info.fs.quick_scan_supported() && info.deep_scan_possible() {
        "full"
    } else {
        "trashOnly"
    };
}

fn fs_kind(raw: &str) -> FsKind {
    match raw {
        "msdos" | "vfat" | "fat" | "fat32" | "fat16" | "fat12" => FsKind::Fat,
        "exfat" => FsKind::ExFat,
        "ntfs" | "ntfs-3g" => FsKind::Ntfs,
        "apfs" => FsKind::Apfs,
        "hfs" | "hfs+" => FsKind::Hfs,
        _ => FsKind::Other,
    }
}

fn fs_display(raw: &str, long_name: Option<&str>) -> String {
    if let Some(n) = long_name {
        for v in ["FAT32", "FAT16", "FAT12"] {
            if n.contains(v) {
                return v.into();
            }
        }
    }
    match raw {
        "msdos" | "vfat" | "fat" | "fat32" => "FAT32".into(),
        "fat16" => "FAT16".into(),
        "exfat" => "exFAT".into(),
        "ntfs" | "ntfs-3g" => "NTFS".into(),
        "apfs" => "APFS".into(),
        "hfs" | "hfs+" => "Mac OS Extended".into(),
        "refs" => "ReFS".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn is_user_volume(mount: &Path, fs: &str) -> bool {
    const SKIP_FS: [&str; 10] = [
        "smbfs", "nfs", "afpfs", "webdav", "cifs", "autofs", "devfs", "ftp", "nullfs", "cd9660",
    ];
    if SKIP_FS.contains(&fs) {
        return false;
    }
    if cfg!(target_os = "macos") {
        let m = mount.to_string_lossy();
        return m == "/" || (m.starts_with("/Volumes/") && m != "/Volumes/Recovery");
    }
    true
}

#[cfg(target_os = "macos")]
mod platform {
    use std::path::PathBuf;
    use std::process::Command;

    use super::{DriveInfo, DriveKind, fs_display, fs_kind};

    /// Fills in the details only `diskutil` knows: bus (USB / SD card), SSD, device node.
    pub fn enrich(info: &mut DriveInfo) {
        let Ok(out) = Command::new("/usr/sbin/diskutil")
            .args(["info", "-plist"])
            .arg(&info.mount)
            .output()
        else {
            return;
        };
        let Ok(plist::Value::Dictionary(d)) = plist::from_bytes::<plist::Value>(&out.stdout) else {
            return;
        };
        let s = |k: &str| {
            d.get(k)
                .and_then(|v| v.as_string())
                .unwrap_or("")
                .to_string()
        };
        let b = |k: &str| d.get(k).and_then(|v| v.as_boolean()).unwrap_or(false);

        let node = s("DeviceNode");
        if let Some(rest) = node.strip_prefix("/dev/disk") {
            info.device = Some(PathBuf::from(format!("/dev/rdisk{rest}")));
            info.drive.id = format!("disk{rest}");
        }
        let vol = s("VolumeName");
        if !vol.is_empty() {
            info.drive.name = vol;
        }
        let fs_type = s("FilesystemType").to_ascii_lowercase();
        if !fs_type.is_empty() {
            info.fs = fs_kind(&fs_type);
            info.drive.file_system = fs_display(&fs_type, Some(&s("FilesystemName")));
        }
        if d.contains_key("SolidState") {
            info.drive.is_ssd = b("SolidState");
        }
        let protocol = s("BusProtocol");
        info.drive.kind = if protocol == "Secure Digital" {
            DriveKind::Sd
        } else if b("Internal") && protocol != "Disk Image" {
            DriveKind::Internal
        } else if protocol == "USB" && b("RemovableMedia") {
            DriveKind::Usb
        } else {
            DriveKind::External
        };
    }
}

#[cfg(windows)]
mod platform {
    use std::path::PathBuf;

    use super::{DriveInfo, DriveKind};

    pub fn enrich(info: &mut DriveInfo) {
        let letter = info
            .drive
            .mount
            .chars()
            .next()
            .filter(|c| c.is_ascii_alphabetic());
        if let Some(l) = letter {
            let l = l.to_ascii_uppercase();
            info.drive.id = l.to_string();
            info.device = Some(PathBuf::from(format!(r"\\.\{l}:")));
            if info.drive.name == info.drive.mount {
                info.drive.name = if info.drive.kind == DriveKind::Usb {
                    format!("USB Drive ({l}:)")
                } else {
                    format!("Local Disk ({l}:)")
                };
            }
            // Windows can't tell a second internal disk from a USB hard drive without
            // the bus type; both stay "internal" (fixed) and USB sticks are "usb".
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub fn enrich(_info: &mut super::DriveInfo) {}
}
