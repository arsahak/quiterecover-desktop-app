//! Types shared by the scanners, the recovery code and the HTTP API.
//! Everything sent to the desktop app is serialized in camelCase.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Photo,
    Video,
    Document,
    Audio,
    Archive,
    Other,
}

impl Category {
    pub fn from_ext(ext: &str) -> Category {
        match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "heic" | "heif" | "webp" | "avif" | "tif"
            | "tiff" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "rw2" | "psd"
            | "svg" => Category::Photo,
            "mp4" | "m4v" | "mov" | "avi" | "mkv" | "webm" | "3gp" | "mts" | "m2ts" | "wmv"
            | "flv" | "f4v" | "mpg" | "mpeg" => Category::Video,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
            | "rtf" | "txt" | "csv" | "pages" | "numbers" | "key" | "epub" | "md" => {
                Category::Document
            }
            "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "wma" | "aiff" | "aif" | "amr"
            | "opus" => Category::Audio,
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "dmg" | "iso" => {
                Category::Archive
            }
            _ => Category::Other,
        }
    }
}

/// How likely the file is to open correctly after recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Chance {
    Excellent,
    Good,
    Poor,
}

/// Where a file was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FoundVia {
    /// Still in the Trash / Recycle Bin: an intact copy.
    Trash,
    /// A deleted entry in the drive's file system: name and folder are known.
    Filesystem,
    /// Found by its content during a deep scan: name and folder were lost.
    Carved,
}

/// A recoverable file, as the desktop app sees it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundFile {
    pub id: String,
    pub name: String,
    pub category: Category,
    pub size: u64,
    /// ISO 8601. Without a time zone when the file system stores local time (FAT, exFAT).
    pub modified: Option<String>,
    /// Original folder, or `None` when only the content was found.
    pub path: Option<String>,
    pub chance: Chance,
    pub found_via: FoundVia,
    /// The app can show this file's content in the preview panel.
    pub previewable: bool,
}

/// Where to read a found file's bytes from. Never sent to the app.
#[derive(Debug, Clone)]
pub enum DataSource {
    /// A normal file that still exists (Trash / Recycle Bin).
    Path(PathBuf),
    /// Byte ranges `(offset, length)` on the scanned raw device, in order.
    Device { runs: Vec<(u64, u64)> },
}

#[derive(Debug, Clone)]
pub struct Found {
    pub file: FoundFile,
    pub source: DataSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanMode {
    Quick,
    Deep,
}

/// Something the user should know about a scan, e.g. a missing permission.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    /// Stable code the app can react to: `full_disk_access`, `needs_admin`,
    /// `permission_denied`, `quick_limited`, `encrypted_drive`, `read_errors`.
    pub code: &'static str,
    pub message: String,
}

impl Warning {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}
