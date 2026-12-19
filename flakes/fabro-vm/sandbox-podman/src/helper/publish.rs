//! One atomic publish path, shared by the workspace rewrites.
//!
//! A rewrite stages the new bytes in a fresh temp entry created in the target's
//! own directory, applies the exact mode with `fchmod`, and only then renames the
//! temp over the target. A failure or interruption at any point therefore leaves
//! the original whole: the only entry that can be short is the helper's own temp,
//! which is removed instead. One implementation serves every rewrite, so sed and
//! the byte write cannot drift apart.

use crate::helper::mutate::{status_error, unlinkat};
use crate::helper::workspace::{classify, cstring};
use crate::helper_wire::WireError;
use std::ffi::CStr;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};

/// How many temp names one publish may try before giving up. Every attempt uses
/// a fresh name, so a collision is another helper's entry rather than a retry of
/// this one.
const TEMP_ATTEMPTS: u64 = 8;

/// Publish `bytes` under `name` by staging a fresh temp entry in the same
/// directory and renaming it over the target.
pub(super) fn publish(
    directory: BorrowedFd,
    name: &CStr,
    bytes: &[u8],
    mode: libc::mode_t,
) -> Result<(), WireError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..TEMP_ATTEMPTS {
        let counter = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = cstring(&format!(".sandbox-tmp-{}-{counter}", std::process::id()))?;
        let opened = match create_exclusive(directory, &temp, mode) {
            Ok(opened) => opened,
            Err(WireError::AlreadyExists) => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = fill(opened, bytes, mode) {
            let _ = unlinkat(directory, &temp, 0);
            return Err(error);
        }
        match renameat(directory, &temp, name) {
            Ok(()) => return Ok(()),
            Err(error) => {
                let _ = unlinkat(directory, &temp, 0);
                return Err(error);
            }
        }
    }
    Err(WireError::AlreadyExists)
}

/// Write `bytes` into one staged descriptor and restate the target's own mode,
/// which the umask may have narrowed.
fn fill(opened: OwnedFd, bytes: &[u8], mode: libc::mode_t) -> Result<(), WireError> {
    let mut file = std::fs::File::from(opened);
    file.write_all(bytes).map_err(classify)?;
    // SAFETY: `file` owns a live descriptor and `fchmod` only reads `mode`.
    match unsafe { libc::fchmod(file.as_raw_fd(), mode) } {
        0 => Ok(()),
        _ => Err(classify(io::Error::last_os_error())),
    }
}

/// Create one new entry beneath `directory` for the helper's own use. `O_EXCL`
/// refuses an existing entry, including a symlink, instead of following it.
fn create_exclusive(
    directory: BorrowedFd,
    name: &CStr,
    mode: libc::mode_t,
) -> Result<OwnedFd, WireError> {
    // SAFETY: `name` is NUL-terminated and both arguments outlive the call, which
    // creates one entry and returns a descriptor.
    let opened = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            mode as libc::c_uint,
        )
    };
    if opened < 0 {
        return Err(classify(io::Error::last_os_error()));
    }
    // SAFETY: a non-negative result is a fresh descriptor this process owns.
    Ok(unsafe { OwnedFd::from_raw_fd(opened) })
}

/// `renameat` within one directory, which the kernel refuses across a mount
/// boundary on its own.
fn renameat(directory: BorrowedFd, from: &CStr, to: &CStr) -> Result<(), WireError> {
    // SAFETY: both names are NUL-terminated and the descriptor outlives the call.
    let status = unsafe {
        libc::renameat(
            directory.as_raw_fd(),
            from.as_ptr(),
            directory.as_raw_fd(),
            to.as_ptr(),
        )
    };
    status_error(status)
}
