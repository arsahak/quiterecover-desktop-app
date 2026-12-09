//! Read-only access to a raw drive (or a disk image file).
//!
//! Raw devices only accept reads at block-aligned offsets with block-sized
//! lengths, so `read_at` takes care of the alignment for its callers.
//! The engine never opens a device for writing.

use std::fs::File;
use std::io;
use std::path::Path;

use crate::util::{align_down, align_up};

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The OS refused: needs an administrator (Windows) or the user declined the password prompt (macOS).
    #[error("permission denied")]
    PermissionDenied,
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub struct RawDevice {
    file: File,
    size: u64,
    block: u64,
}

impl RawDevice {
    /// Opens a raw device. On macOS, when the device belongs to root, asks the
    /// user for an administrator password through the system's `authopen` tool.
    pub fn open(path: &Path, size_hint: Option<u64>) -> Result<Self, OpenError> {
        let file = match open_read_only(path) {
            Ok(f) => f,
            Err(e) if is_permission(&e) => {
                #[cfg(target_os = "macos")]
                {
                    macos::authopen(path).map_err(|e| {
                        if is_permission(&e) {
                            OpenError::PermissionDenied
                        } else {
                            OpenError::Io(e)
                        }
                    })?
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = e;
                    return Err(OpenError::PermissionDenied);
                }
            }
            Err(e) => return Err(e.into()),
        };
        Self::from_file(file, size_hint)
    }

    /// Checks whether the device can be read without asking the user anything.
    pub fn probe(path: &Path) -> Result<(), OpenError> {
        match open_read_only(path) {
            Ok(_) => Ok(()),
            Err(e) if is_permission(&e) => Err(OpenError::PermissionDenied),
            Err(e) => Err(e.into()),
        }
    }

    fn from_file(file: File, size_hint: Option<u64>) -> Result<Self, OpenError> {
        let meta = file.metadata()?;
        let (size, block) = if meta.is_file() {
            (meta.len(), 512)
        } else {
            device_geometry(&file, size_hint)?
        };
        Ok(Self { file, size, block })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Reads up to `buf.len()` bytes at `offset`. Returns fewer only at the end of the device.
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let want = (buf.len() as u64).min(self.size - offset);
        let start = align_down(offset, self.block);
        let end = align_up(offset + want, self.block).min(self.size);

        if start == offset && end == offset + want {
            let n = read_full(&self.file, offset, &mut buf[..want as usize])?;
            return Ok(n);
        }
        let mut tmp = vec![0u8; (end - start) as usize];
        let n = read_full(&self.file, start, &mut tmp)?;
        let skip = (offset - start) as usize;
        if n <= skip {
            return Ok(0);
        }
        let got = (n - skip).min(want as usize);
        buf[..got].copy_from_slice(&tmp[skip..skip + got]);
        Ok(got)
    }

    /// Reads exactly `len` bytes, or fewer at the end of the device.
    pub fn read_vec(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut v = vec![0u8; len];
        let n = self.read_at(offset, &mut v)?;
        v.truncate(n);
        Ok(v)
    }
}

fn is_permission(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(1) // EPERM
}

fn read_full(file: &File, mut offset: u64, mut buf: &mut [u8]) -> io::Result<usize> {
    let mut total = 0;
    while !buf.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, buf, offset);
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, buf, offset);
        match n {
            Ok(0) => break,
            Ok(n) => {
                total += n;
                offset += n as u64;
                buf = &mut buf[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

#[cfg(unix)]
fn open_read_only(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn open_read_only(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // Share read + write so a mounted volume can still be used by Windows.
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(path)
}

#[cfg(target_os = "macos")]
fn device_geometry(file: &File, size_hint: Option<u64>) -> io::Result<(u64, u64)> {
    use std::os::fd::AsRawFd;
    // <sys/disk.h>: DKIOCGETBLOCKSIZE = _IOR('d', 24, u32), DKIOCGETBLOCKCOUNT = _IOR('d', 25, u64)
    const DKIOCGETBLOCKSIZE: libc::c_ulong = 0x4004_6418;
    const DKIOCGETBLOCKCOUNT: libc::c_ulong = 0x4008_6419;
    let fd = file.as_raw_fd();
    let mut bs: u32 = 0;
    let mut count: u64 = 0;
    // SAFETY: both ioctls write one integer of the given size into the pointer.
    let ok = unsafe {
        libc::ioctl(fd, DKIOCGETBLOCKSIZE, &mut bs as *mut u32) == 0
            && libc::ioctl(fd, DKIOCGETBLOCKCOUNT, &mut count as *mut u64) == 0
    };
    if ok && bs > 0 && count > 0 {
        return Ok((count * bs as u64, bs as u64));
    }
    match size_hint {
        Some(s) => Ok((align_down(s, 4096), 4096)),
        None => Err(io::Error::other("cannot read the device size")),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn device_geometry(file: &File, size_hint: Option<u64>) -> io::Result<(u64, u64)> {
    use std::io::{Seek, SeekFrom};
    let mut f = file.try_clone()?;
    let size = f
        .seek(SeekFrom::End(0))
        .ok()
        .filter(|s| *s > 0)
        .or(size_hint);
    size.map(|s| (align_down(s, 4096), 4096))
        .ok_or_else(|| io::Error::other("cannot read the device size"))
}

#[cfg(windows)]
fn device_geometry(_file: &File, size_hint: Option<u64>) -> io::Result<(u64, u64)> {
    // Volume handles (\\.\E:) read in whole sectors; 4096 also covers 512-byte drives.
    size_hint
        .map(|s| (align_down(s, 4096), 4096))
        .ok_or_else(|| io::Error::other("cannot read the device size"))
}

#[cfg(target_os = "macos")]
mod macos {
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::path::Path;
    use std::process::{Command, Stdio};

    /// Asks macOS for read access to a root-owned device.
    ///
    /// `/usr/libexec/authopen` shows the standard administrator password
    /// dialog, opens the device itself and hands the open file descriptor back
    /// over a Unix socket. The engine never runs as root.
    pub fn authopen(path: &Path) -> io::Result<File> {
        let mut fds = [0i32; 2];
        // SAFETY: socketpair fills both slots with new descriptors on success.
        if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the descriptors were just created and are owned only here.
        let ours = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let theirs = unsafe { OwnedFd::from_raw_fd(fds[1]) };

        let mut cmd = Command::new("/usr/libexec/authopen");
        cmd.arg("-stdoutpipe")
            .arg("-o")
            .arg(libc::O_RDONLY.to_string())
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(theirs))
            .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        // Drop our copy of the child's end, or recvmsg would never see EOF.
        drop(cmd);

        let mut byte = [0u8; 1];
        let mut iov = libc::iovec {
            iov_base: byte.as_mut_ptr().cast(),
            iov_len: 1,
        };
        // SAFETY: CMSG_SPACE only computes a size.
        let space = unsafe { libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) } as usize;
        let mut control = vec![0u8; space];
        // SAFETY: msghdr is plain data; zero is a valid starting state.
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = space as _;

        // SAFETY: msg points at live buffers for the whole call.
        let n = unsafe { libc::recvmsg(ours.as_raw_fd(), &mut msg, 0) };
        let status = child.wait()?;
        if n <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("authopen did not grant access ({status})"),
            ));
        }
        // SAFETY: msg was filled by recvmsg; the macros only walk its control buffer.
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            if cmsg.is_null()
                || (*cmsg).cmsg_level != libc::SOL_SOCKET
                || (*cmsg).cmsg_type != libc::SCM_RIGHTS
            {
                return Err(io::Error::other("authopen sent no file descriptor"));
            }
            let fd = std::ptr::read_unaligned(libc::CMSG_DATA(cmsg) as *const libc::c_int);
            Ok(File::from_raw_fd(fd))
        }
    }
}
