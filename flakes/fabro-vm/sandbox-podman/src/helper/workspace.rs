//! Guest workspace handle: one directory descriptor, with every caller path
//! resolved beneath it.
//!
//! A guest path is a sandbox-absolute string prefixed with the workspace root.
//! That prefix is stripped lexically and never used to reopen anything: the root
//! is opened once, and each lookup is an `openat2` beneath that descriptor with
//! `RESOLVE_BENEATH` (nothing resolves above it), `RESOLVE_NO_XDEV` (a nested
//! mount is not traversed) and `RESOLVE_NO_MAGICLINKS` (no `/proc/self/fd`-style
//! links). The final component is described with `fstatat(AT_SYMLINK_NOFOLLOW)`
//! and opened only when it really is a directory, so `ls` and `stat` describe a
//! symlink without following it, and no device, named pipe, or socket is ever
//! opened -- an `O_DIRECTORY` open of one is refused by the kernel before that
//! file's `open` could block.
//!
//! Every failure is a [`WireError`] category; no path, name, or file content is
//! echoed, so a rejected path reads the same whether or not its target exists.

use crate::helper::search;
use crate::helper_wire::{Entry, EntryKind, FileRequest, FileResponse, Response, WireError};
use std::ffi::{CStr, CString, c_int};
use std::io;
use std::mem::{MaybeUninit, size_of};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

/// The workspace root inside the container: a size- and inode-limited tmpfs
/// mount. The descriptor root is a constructor parameter rather than this
/// constant so tests can root the same code at another directory.
pub const WORKSPACE_ROOT: &str = "/workspace";

/// Buffer for one `getdents64` call. A listing is read in as many buffers as it
/// needs, so this only bounds the per-syscall size.
const DENTS_LIMIT: usize = 8 * 1024;

/// Design budget: bytes of one file transfer, in either direction. A read over
/// it is refused before a byte is emitted and a write over it is refused
/// without touching the filesystem.
pub const FILE_LIMIT: u64 = 4 * 1024 * 1024;

pub struct Workspace {
    /// Lexical prefix every guest path must carry. Only string handling uses
    /// it; resolution uses `root`.
    prefix: String,
    root: OwnedFd,
}

impl Workspace {
    /// Root a workspace handle at `prefix`, an absolute path whose directory
    /// descriptor anchors every later lookup.
    pub fn open(prefix: &str) -> Result<Self, WireError> {
        let prefix = prefix.trim_end_matches('/');
        if prefix.is_empty() || !prefix.starts_with('/') {
            return Err(WireError::InvalidPath);
        }
        let directory = std::fs::File::open(prefix).map_err(classify)?;
        if !directory.metadata().map_err(classify)?.is_dir() {
            return Err(WireError::NotDirectory);
        }
        Ok(Self {
            prefix: prefix.to_owned(),
            root: directory.into(),
        })
    }

    /// One directory listing, in name order.
    pub fn ls(&self, path: &str) -> Result<FileResponse, WireError> {
        let directory = self.listable(self.relative(path)?)?;
        let mut entries = Vec::new();
        for name in names(directory.as_fd())? {
            let at = cstring(&name)?;
            entries.push(entry(name, &describe(directory.as_fd(), &at)?));
        }
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(FileResponse::Ls { entries })
    }

    /// Metadata for one path, describing a final symlink rather than following
    /// it.
    pub fn stat(&self, path: &str) -> Result<FileResponse, WireError> {
        let (parent, leaf) = self.parent(self.relative(path)?)?;
        let at = if leaf.is_empty() {
            cstring(".")?
        } else {
            cstring(&leaf)?
        };
        // A `stat` of the workspace itself reports the root's own name.
        let name = if leaf.is_empty() {
            self.root_name().to_owned()
        } else {
            leaf
        };
        Ok(FileResponse::Stat {
            entry: entry(name, &describe(parent.as_fd(), &at)?),
        })
    }

    /// Validate one guest path and return it relative to the root, where an
    /// empty result is the root itself. Every rejection is `InvalidPath`.
    pub(super) fn relative<'a>(&self, path: &'a str) -> Result<&'a str, WireError> {
        let rest = path
            .strip_prefix(self.prefix.as_str())
            .ok_or(WireError::InvalidPath)?;
        let relative = match rest.strip_prefix('/') {
            Some(relative) => relative,
            None if rest.is_empty() => "",
            None => return Err(WireError::InvalidPath),
        };
        // A component is only ever a plain name: `.` and `..` are refused here
        // rather than resolved, and an empty component (a trailing or doubled
        // slash) would let the kernel dereference a final symlink we mean to
        // describe.
        if !relative.is_empty() {
            for component in relative.split('/') {
                if component.is_empty() || component == "." || component == ".." {
                    return Err(WireError::InvalidPath);
                }
            }
        }
        Ok(relative)
    }

    /// The root's own entry name, for a `stat` of the workspace itself.
    fn root_name(&self) -> &str {
        self.prefix.rsplit('/').next().unwrap_or_default()
    }

    /// The sandbox path a caller would submit for `relative`, where an empty
    /// `relative` is the workspace root itself. Only result fields are built
    /// from it; resolution always goes through the root descriptor.
    pub(super) fn guest_path(&self, relative: &str) -> String {
        if relative.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{relative}", self.prefix)
        }
    }

    /// Split a validated relative path into its parent directory -- opened
    /// beneath the root descriptor -- and its final component, which this never
    /// resolves. An empty final component means the root.
    fn parent(&self, relative: &str) -> Result<(OwnedFd, String), WireError> {
        let (parent, leaf) = relative.rsplit_once('/').unwrap_or(("", relative));
        Ok((self.directory(parent)?, leaf.to_owned()))
    }

    /// Open one validated relative path as a directory, so that every component
    /// (and any symlink among them) resolves only beneath the root. The root is
    /// reopened rather than duplicated: a duplicate shares the directory offset,
    /// so a second listing would start where the first ended.
    pub(super) fn directory(&self, relative: &str) -> Result<OwnedFd, WireError> {
        let relative = if relative.is_empty() { "." } else { relative };
        open_beneath(self.root.as_fd(), &cstring(relative)?)
    }

    /// Open the directory a listing was asked for. The final component is
    /// described first, so a symlink is reported as not being a directory
    /// instead of being followed to its target.
    fn listable(&self, relative: &str) -> Result<OwnedFd, WireError> {
        let (parent, leaf) = self.parent(relative)?;
        if leaf.is_empty() {
            return Ok(parent);
        }
        let name = cstring(&leaf)?;
        if kind(describe(parent.as_fd(), &name)?.st_mode) != EntryKind::Directory {
            return Err(WireError::NotDirectory);
        }
        open_beneath(parent.as_fd(), &name)
    }
}

/// Answer one file request from the workspace rooted at `workspace`, opening the
/// handle on first use so a session that never touches the workspace never needs
/// it.
///
/// The read-only lookups, the directory and metadata mutations, and the bounded
/// search and replacement are answered here. None of these arms consumes or
/// emits a payload frame: the byte transfer needs both streams, so the keeper
/// routes it to the `file` dispatch instead.
pub fn dispatch(workspace: &mut Option<Workspace>, request: &FileRequest) -> Response {
    let outcome = match request {
        FileRequest::Ls { path } => attached(workspace).and_then(|opened| opened.ls(path)),
        FileRequest::Stat { path } => attached(workspace).and_then(|opened| opened.stat(path)),
        FileRequest::Mkdir {
            path,
            mode,
            parents,
        } => attached(workspace).and_then(|opened| opened.mkdir(path, *mode, *parents)),
        FileRequest::Rm { path, recursive } => {
            attached(workspace).and_then(|opened| opened.rm(path, *recursive))
        }
        FileRequest::Chmod {
            path,
            mode,
            uid,
            gid,
            recursive,
        } => attached(workspace)
            .and_then(|opened| opened.chmod(path, *mode, *uid, *gid, *recursive)),
        FileRequest::Mv {
            src,
            dst,
            overwrite,
        } => attached(workspace).and_then(|opened| opened.mv(src, dst, *overwrite)),
        FileRequest::Grep { .. } | FileRequest::Sed { .. } => {
            search::dispatch(workspace, request)
        }
        // Byte transfers are answered by the `file` dispatch, which the keeper
        // calls with the request and reply streams.
        _ => return Response::Error(WireError::Unsupported),
    };
    match outcome {
        Ok(response) => Response::File(response),
        Err(error) => Response::Error(error),
    }
}

/// The workspace handle, opened on first use. A failed open is a category reply
/// that the next request retries, not a session failure.
pub(super) fn attached(workspace: &mut Option<Workspace>) -> Result<&Workspace, WireError> {
    if workspace.is_none() {
        *workspace = Some(Workspace::open(WORKSPACE_ROOT)?);
    }
    // Just attached, so the fallback category is never observed.
    workspace.as_ref().ok_or(WireError::Io)
}

pub(super) fn cstring(name: &str) -> Result<CString, WireError> {
    CString::new(name).map_err(|_| WireError::InvalidPath)
}

/// One `linux_dirent64` record header. The padded name follows it at offset
/// 19, so the header is packed and only the record length is needed to reach
/// the next record.
#[repr(C, packed)]
struct Dirent64 {
    ino: u64,
    offset: i64,
    length: u16,
    kind: u8,
}

/// The names in `directory`, without `.` and `..`.
pub(super) fn names(directory: BorrowedFd) -> Result<Vec<String>, WireError> {
    let mut buffer = vec![0u8; DENTS_LIMIT];
    let mut names = Vec::new();
    loop {
        // SAFETY: `getdents64` fills at most `buffer.len()` bytes of `buffer`
        // and reports how many it wrote.
        let read = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                directory.as_raw_fd(),
                buffer.as_mut_ptr(),
                buffer.len(),
            )
        };
        if read < 0 {
            return Err(classify(io::Error::last_os_error()));
        }
        let read = read as usize;
        if read == 0 {
            return Ok(names);
        }
        let mut offset = 0;
        while offset < read {
            // SAFETY: the kernel reported `read` bytes of whole records, each
            // with a full header, and `read_unaligned` requires no alignment.
            let header = unsafe {
                std::ptr::read_unaligned(buffer.as_ptr().add(offset) as *const Dirent64)
            };
            let length = usize::from(header.length);
            let start = offset + size_of::<Dirent64>();
            let end = offset + length;
            if end > read || start >= end {
                return Err(WireError::Io);
            }
            let field = &buffer[start..end];
            offset = end;
            let field = match field.iter().position(|byte| *byte == 0) {
                Some(end) => &field[..end],
                None => field,
            };
            if field == b"." || field == b".." {
                continue;
            }
            // A name that is not UTF-8 cannot be spelled in the contract, and
            // rewriting it would describe a different entry.
            names.push(String::from_utf8(field.to_vec()).map_err(|_| WireError::Io)?);
        }
    }
}

/// Describe one name relative to an already-open directory, never following a
/// final symlink.
pub(super) fn describe(directory: BorrowedFd, name: &CStr) -> Result<libc::stat, WireError> {
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `fstatat` reads the NUL-terminated name and writes one `stat`
    // into a pointer valid for exactly that.
    let status = unsafe {
        libc::fstatat(
            directory.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if status != 0 {
        return Err(classify(io::Error::last_os_error()));
    }
    // SAFETY: the call succeeded, so the struct was initialized.
    Ok(unsafe { stat.assume_init() })
}

/// Open one directory beneath `directory` under the design's resolution
/// controls. Only directories are ever opened: `O_DIRECTORY` is refused for any
/// other file kind before that file's `open`, so a named pipe cannot block here.
fn open_beneath(directory: BorrowedFd, name: &CStr) -> Result<OwnedFd, WireError> {
    resolve(
        directory,
        name,
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
    )
}

/// As [`open_beneath`], but a final symlink is a resolution failure (`ELOOP`)
/// rather than followed. Mutations resolve their parent directory this way, so
/// no component of a submitted path can be redirected by a link.
pub(super) fn open_beneath_nofollow(
    directory: BorrowedFd,
    name: &CStr,
) -> Result<OwnedFd, WireError> {
    resolve(
        directory,
        name,
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
    )
}

/// Open one regular file beneath `directory` under the same resolution controls
/// as a directory open. The caller describes the entry first, but a workload can
/// swap a regular file for a named pipe in that window, so the open is
/// non-blocking: `O_NONBLOCK` is a no-op for a regular file and keeps the bound
/// "do not block on named pipes" true for the open itself.
pub(super) fn open_file_nofollow(
    directory: BorrowedFd,
    name: &CStr,
) -> Result<OwnedFd, WireError> {
    resolve(
        directory,
        name,
        libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
    )
}

fn resolve(directory: BorrowedFd, name: &CStr, flags: c_int) -> Result<OwnedFd, WireError> {
    // `open_how` is non-exhaustive and has no `Default`, so it is zeroed --
    // which is the kernel's own "no options" value for every field -- and then
    // filled in.
    // SAFETY: `open_how` is three plain integers, so all-zero bits are valid.
    let mut how = unsafe { MaybeUninit::<libc::open_how>::zeroed().assume_init() };
    how.flags = flags as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_MAGICLINKS | libc::RESOLVE_NO_XDEV;
    // SAFETY: the syscall reads a NUL-terminated name and one `open_how` of the
    // size passed, and returns a new descriptor or a negative errno.
    let opened = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            directory.as_raw_fd(),
            name.as_ptr(),
            &how as *const libc::open_how,
            size_of::<libc::open_how>(),
        )
    };
    if opened < 0 {
        return Err(classify(io::Error::last_os_error()));
    }
    // SAFETY: a non-negative result is a fresh descriptor this process owns.
    Ok(unsafe { OwnedFd::from_raw_fd(opened as c_int) })
}

/// Metadata of one entry as the contract describes it. `size` is the entry's own
/// size, which for a symlink is the length of its target name.
fn entry(name: String, metadata: &libc::stat) -> Entry {
    Entry {
        name,
        kind: kind(metadata.st_mode),
        size: u64::try_from(metadata.st_size).unwrap_or_default(),
        mode: metadata.st_mode & 0o777,
        mtime_ms: mtime_ms(metadata.st_mtime, metadata.st_mtime_nsec),
    }
}

/// One modification time in milliseconds since the epoch, from the same metadata
/// as everything else reported about the entry.
pub(super) fn mtime_ms(seconds: i64, nanoseconds: i64) -> i64 {
    seconds * 1_000 + nanoseconds / 1_000_000
}

/// The contract's entry kind for one `st_mode`.
pub(super) fn kind(mode: libc::mode_t) -> EntryKind {
    match mode & libc::S_IFMT {
        libc::S_IFREG => EntryKind::File,
        libc::S_IFDIR => EntryKind::Directory,
        libc::S_IFLNK => EntryKind::Symlink,
        _ => EntryKind::Other,
    }
}

/// Map one kernel error onto its wire category, without reporting what produced
/// it.
pub(super) fn classify(error: io::Error) -> WireError {
    match error.raw_os_error() {
        Some(libc::ENOENT) => WireError::NotFound,
        Some(libc::ENOTDIR) => WireError::NotDirectory,
        Some(libc::EEXIST) => WireError::AlreadyExists,
        Some(libc::ENOTEMPTY) => WireError::DirectoryNotEmpty,
        Some(libc::EACCES | libc::EPERM) => WireError::PermissionDenied,
        // `EXDEV` is the kernel refusing to resolve above the descriptor or
        // across a mount, `ELOOP` a magic link or a link loop, and `EAGAIN` a
        // resolution it could not complete safely. All of them reject the
        // submitted path without describing anything.
        Some(libc::EXDEV | libc::ELOOP | libc::EAGAIN | libc::ENAMETOOLONG) => {
            WireError::InvalidPath
        }
        // A kernel without `openat2`, or one that rejects the request shape.
        Some(libc::ENOSYS | libc::EINVAL) => WireError::Unsupported,
        Some(libc::EMFILE | libc::ENFILE | libc::ENOMEM) => WireError::LimitExceeded,
        _ => WireError::Io,
    }
}
