//! Confined workspace mutations: directory creation and removal, renames, and
//! mode/ownership changes.
//!
//! Each mutation resolves its parent through the same `openat2` beneath-the-root
//! seam the lookups use, then hands the kernel a validated single final name, so
//! no path string is ever built and reopened. The recursive walks work by
//! descriptor and describe every child without following it: a symlinked
//! directory is unlinked or skipped, never entered. Every failure is a
//! [`WireError`] category carrying no path, name, or content.

use crate::helper::workspace::{
    Workspace, classify, cstring, describe, kind, names, open_beneath_nofollow,
};
use crate::helper_wire::{EntryKind, FileResponse, WireError};
use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};

/// The permission bits a caller may set: the contract's `mode` is an ordinary
/// octal mode, so the set-id and sticky bits are dropped.
pub(super) const MODE_BITS: u32 = 0o777;

/// Mode of a directory `mkdir -p` creates as an intermediate, matching the
/// shell's own default.
const INTERMEDIATE_MODE: libc::mode_t = 0o755;

/// `(uid, gid)` to restate, where an unstated half is the kernel's
/// "leave this one alone" sentinel.
type Owner = (libc::uid_t, libc::gid_t);

impl Workspace {
    /// Create one directory. `parents` also creates missing intermediates and
    /// treats an existing final directory as that command's success case, like
    /// `mkdir -p`. The requested mode is applied after creation so the
    /// container's umask cannot narrow it.
    pub fn mkdir(&self, path: &str, mode: u32, parents: bool) -> Result<FileResponse, WireError> {
        let mode = mode & MODE_BITS;
        let (parent, name) = self.split(path, parents)?;
        match mkdirat(parent.as_fd(), &name, mode) {
            // The umask applied by `mkdirat` only ever clears bits, so this
            // widens the new directory to exactly what was asked for.
            Ok(()) => set_mode(parent.as_fd(), &name, mode).map(|()| FileResponse::Created),
            Err(WireError::AlreadyExists) if parents => {
                if kind(describe(parent.as_fd(), &name)?.st_mode) == EntryKind::Directory {
                    Ok(FileResponse::Created)
                } else {
                    Err(WireError::AlreadyExists)
                }
            }
            Err(error) => Err(error),
        }
    }

    /// Remove one entry. A file or symlink is unlinked -- a symlink is removed
    /// rather than its target descended -- and a directory is removed only when
    /// empty unless `recursive` takes the whole tree.
    pub fn rm(&self, path: &str, recursive: bool) -> Result<FileResponse, WireError> {
        let (parent, name) = self.split(path, false)?;
        if kind(describe(parent.as_fd(), &name)?.st_mode) == EntryKind::Directory {
            if recursive {
                remove_tree(parent.as_fd(), &name)?;
            } else {
                unlinkat(parent.as_fd(), &name, libc::AT_REMOVEDIR)?;
            }
        } else {
            unlinkat(parent.as_fd(), &name, 0)?;
        }
        Ok(FileResponse::Removed)
    }

    /// Change permission bits, and restate ownership this helper already holds.
    ///
    /// A symlink has no mode of its own and its target's mode is not this
    /// entry's to change, so a symlink is skipped and never followed. Ownership
    /// is policy rather than privilege: omitting it changes nothing, the
    /// helper's own effective ids may be restated, and any other owner is
    /// refused before a single entry is written. `count` is how many entries the
    /// mode was applied to.
    pub fn chmod(
        &self,
        path: &str,
        mode: u32,
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
    ) -> Result<FileResponse, WireError> {
        let (parent, name) = self.split(path, false)?;
        let owner = match (uid, gid) {
            (None, None) => None,
            (uid, gid) => {
                let (own_uid, own_gid) = own_ids();
                if uid.is_some_and(|uid| uid != own_uid) || gid.is_some_and(|gid| gid != own_gid) {
                    return Err(WireError::PermissionDenied);
                }
                Some((
                    uid.unwrap_or(libc::uid_t::MAX),
                    gid.unwrap_or(libc::gid_t::MAX),
                ))
            }
        };
        let mut count = 0;
        update(
            parent.as_fd(),
            &name,
            mode & MODE_BITS,
            owner,
            recursive,
            &mut count,
        )?;
        Ok(FileResponse::Updated { count })
    }

    /// Rename one workspace entry. `overwrite` replaces an existing destination
    /// atomically; without it the destination must not exist, which
    /// `renameat2(RENAME_NOREPLACE)` decides in the kernel rather than in a
    /// check this code would then race.
    ///
    /// `renameat2` is required rather than the fallback existence check: it is
    /// available since Linux 3.15, so a kernel without it reports `Unsupported`
    /// instead of accepting a racy pre-check.
    pub fn mv(&self, src: &str, dst: &str, overwrite: bool) -> Result<FileResponse, WireError> {
        let (src_parent, src_name) = self.split(src, false)?;
        let (dst_parent, dst_name) = self.split(dst, false)?;
        // SAFETY: both names are NUL-terminated and both descriptors are open
        // for the duration of the call, which only reads them.
        let status = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                src_parent.as_raw_fd(),
                src_name.as_ptr(),
                dst_parent.as_raw_fd(),
                dst_name.as_ptr(),
                if overwrite {
                    0
                } else {
                    libc::RENAME_NOREPLACE as libc::c_uint
                },
            )
        };
        if status != 0 {
            let error = io::Error::last_os_error();
            // `EINVAL` is the kernel refusing to move a directory inside
            // itself, so it is a rejected path rather than a failed operation.
            return Err(match error.raw_os_error() {
                Some(libc::EINVAL) => WireError::InvalidPath,
                _ => classify(error),
            });
        }
        Ok(FileResponse::Moved)
    }

    /// Validate one guest path and resolve its parent directory beneath the root
    /// descriptor. With `create`, a missing component of the parent is created
    /// as an intermediate; the final component is always left to the caller.
    pub(super) fn split(&self, path: &str, create: bool) -> Result<(OwnedFd, CString), WireError> {
        let relative = self.relative(path)?;
        let (parent, leaf) = relative.rsplit_once('/').unwrap_or(("", relative));
        // The root itself is not an entry a mutation can address.
        if leaf.is_empty() {
            return Err(WireError::InvalidPath);
        }
        let mut directory = self.directory("")?;
        if !parent.is_empty() {
            for component in parent.split('/') {
                let name = cstring(component)?;
                directory = match open_beneath_nofollow(directory.as_fd(), &name) {
                    Ok(opened) => opened,
                    Err(WireError::NotFound) if create => {
                        mkdirat(directory.as_fd(), &name, INTERMEDIATE_MODE)?;
                        set_mode(directory.as_fd(), &name, INTERMEDIATE_MODE)?;
                        open_beneath_nofollow(directory.as_fd(), &name)?
                    }
                    // `O_NOFOLLOW` and `O_DIRECTORY` together report a
                    // symlinked component as `NotDirectory`, because the link
                    // is not the directory the kernel was asked for. A link
                    // reached this way is a rejected path, not a
                    // non-directory the caller named.
                    Err(error) => {
                        if kind(describe(directory.as_fd(), &name)?.st_mode)
                            == EntryKind::Symlink
                        {
                            return Err(WireError::InvalidPath);
                        }
                        return Err(error);
                    }
                };
            }
        }
        Ok((directory, cstring(leaf)?))
    }
}

/// Remove one directory tree depth-first, by descriptor. The directory is
/// removed through its parent's descriptor because after its children are gone
/// its own descriptor no longer names it.
fn remove_tree(parent: BorrowedFd, name: &CStr) -> Result<(), WireError> {
    let directory = open_beneath_nofollow(parent, name)?;
    for child in names(directory.as_fd())? {
        let child = cstring(&child)?;
        if kind(describe(directory.as_fd(), &child)?.st_mode) == EntryKind::Directory {
            remove_tree(directory.as_fd(), &child)?;
        } else {
            unlinkat(directory.as_fd(), &child, 0)?;
        }
    }
    unlinkat(parent, name, libc::AT_REMOVEDIR)
}

/// Apply one mode -- and, when requested, one ownership -- to an entry and, with
/// `recursive`, to every descendant it is not a symlink to. A directory is
/// rewritten after its children: a mode without the owner's search bit would
/// otherwise hide the subtree the walk has still to open.
fn update(
    directory: BorrowedFd,
    name: &CStr,
    mode: libc::mode_t,
    owner: Option<Owner>,
    recursive: bool,
    count: &mut u64,
) -> Result<(), WireError> {
    let metadata = describe(directory, name)?;
    let entry_kind = kind(metadata.st_mode);
    if entry_kind == EntryKind::Symlink {
        return Ok(());
    }
    if recursive && entry_kind == EntryKind::Directory {
        let opened = open_beneath_nofollow(directory, name)?;
        for child in names(opened.as_fd())? {
            update(
                opened.as_fd(),
                &cstring(&child)?,
                mode,
                owner,
                recursive,
                count,
            )?;
        }
    }
    if let Some((uid, gid)) = owner {
        // Ownership first: the kernel clears the set-id bits a chown replaces.
        chownat(directory, name, uid, gid)?;
    }
    // `fchmodat` cannot refuse a final symlink here, so the worst case is a
    // chmod on a file the workload already owns.
    set_mode(directory, name, mode)?;
    *count += 1;
    Ok(())
}

/// The helper's own effective identity, which a request may restate.
fn own_ids() -> (libc::uid_t, libc::gid_t) {
    // SAFETY: both calls are argument-free reads of this process's credentials.
    unsafe { (libc::geteuid(), libc::getegid()) }
}

/// `mkdirat` with one validated final name. The umask may narrow `mode`; the
/// caller applies the exact mode afterwards.
fn mkdirat(directory: BorrowedFd, name: &CStr, mode: libc::mode_t) -> Result<(), WireError> {
    // SAFETY: `name` is NUL-terminated and both arguments are valid for the
    // duration of the call, which creates one directory and returns an errno.
    let status = unsafe { libc::mkdirat(directory.as_raw_fd(), name.as_ptr(), mode) };
    status_error(status)
}

/// `unlinkat` with one validated final name; `flags` selects a directory
/// removal.
pub(super) fn unlinkat(
    directory: BorrowedFd,
    name: &CStr,
    flags: libc::c_int,
) -> Result<(), WireError> {
    // SAFETY: `name` is NUL-terminated and both arguments are valid for the
    // duration of the call, which unlinks one entry and returns an errno.
    let status = unsafe { libc::unlinkat(directory.as_raw_fd(), name.as_ptr(), flags) };
    status_error(status)
}

/// Apply an exact mode to one named entry. Only callers that created the entry
/// or described it as not being a symlink reach this, so the final component it
/// may follow is still an entry inside the workspace.
fn set_mode(directory: BorrowedFd, name: &CStr, mode: libc::mode_t) -> Result<(), WireError> {
    // SAFETY: `name` is NUL-terminated and both arguments are valid for the
    // duration of the call, which changes one mode and returns an errno.
    let status = unsafe { libc::fchmodat(directory.as_raw_fd(), name.as_ptr(), mode, 0) };
    status_error(status)
}

/// Restate one entry's owner, never following a final symlink.
fn chownat(
    directory: BorrowedFd,
    name: &CStr,
    uid: libc::uid_t,
    gid: libc::gid_t,
) -> Result<(), WireError> {
    // SAFETY: `name` is NUL-terminated and both arguments are valid for the
    // duration of the call, which changes one owner and returns an errno.
    let status = unsafe {
        libc::fchownat(
            directory.as_raw_fd(),
            name.as_ptr(),
            uid,
            gid,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    status_error(status)
}

pub(super) fn status_error(status: libc::c_int) -> Result<(), WireError> {
    if status == 0 {
        return Ok(());
    }
    Err(classify(io::Error::last_os_error()))
}
