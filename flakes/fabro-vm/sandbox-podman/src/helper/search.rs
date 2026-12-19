//! Bounded workspace search and replacement.
//!
//! grep and sed share one walker. It descends from the requested path by
//! descriptor only (`open_beneath_nofollow`, one component at a time), never
//! follows a symlink, never leaves the workspace's own filesystem, and touches
//! regular files alone: a named pipe, device, or socket is described and skipped,
//! never opened. Entries are visited in name order, so one tree always answers
//! with the same result.
//!
//! Matching is a Rust `regex` and `glob` patterns, never a shell. Hitting a budget
//! is reported (`truncated`, or one file's own outcome), not raised as a request
//! failure, and every request-level failure is a [`WireError`] category carrying
//! no path, name, or content.

use crate::helper::mutate::{status_error, unlinkat};
use crate::helper::workspace::{
    Workspace, attached, classify, cstring, describe, kind, names, open_beneath_nofollow,
    open_file_nofollow,
};
use crate::helper_wire::{EntryKind, FileRequest, FileResponse, GrepMatch, SedFileResult, WireError};
use glob::Pattern;
use regex::{Regex, RegexBuilder};
use std::ffi::CStr;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};

/// Design budgets: visited entries, returned grep matches, bytes of a matched
/// line, bytes of one file, temp-name attempts.
const ENTRY_LIMIT: usize = 4_096;
const MATCH_LIMIT: u64 = 1_000;
const LINE_LIMIT: u64 = 4_096;
const FILE_LIMIT: u64 = 4 * 1024 * 1024;
const TEMP_ATTEMPTS: u64 = 8;

/// Marks a matched line that was cut to `max_line_bytes`.
const ELLIPSIS: char = '\u{2026}';

/// Answer one grep or sed request. Options are validated before the walk starts,
/// so a malformed pattern is refused before a single entry is read.
pub(super) fn dispatch(
    workspace: &mut Option<Workspace>,
    request: &FileRequest,
) -> Result<FileResponse, WireError> {
    match request {
        FileRequest::Grep {
            path,
            pattern,
            recursive,
            ignore_case,
            include_glob,
            exclude_glob,
            max_matches,
            max_line_bytes,
        } => {
            let selector = Selector::new(*recursive, include_glob, exclude_glob)?;
            attached(workspace)?.grep(
                path,
                pattern,
                &selector,
                *ignore_case,
                *max_matches,
                *max_line_bytes,
            )
        }
        FileRequest::Sed {
            files,
            path,
            recursive,
            include_glob,
            exclude_glob,
            pattern,
            replacement,
            regex,
            first_only,
            ignore_case,
        } => {
            let matcher = Matcher::new(pattern, replacement, *regex, *ignore_case, *first_only)?;
            // Exactly one of `path` and `files` selects the target set.
            match (path, files.is_empty()) {
                (Some(root), true) => {
                    let selector = Selector::new(*recursive, include_glob, exclude_glob)?;
                    attached(workspace)?.sed(root, &selector, &matcher)
                }
                (None, false) => attached(workspace)?.sed_files(files, &matcher),
                _ => Err(WireError::InvalidRequest),
            }
        }
        _ => Err(WireError::Unsupported),
    }
}

/// Which visited files a search looks at. A glob is matched against the path
/// relative to the requested root, where `**` spans directories.
pub(super) struct Selector {
    recursive: bool,
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
}

impl Selector {
    /// A malformed glob is the caller's pattern, so it is the same category as a
    /// malformed regex.
    pub(super) fn new(
        recursive: bool,
        include_glob: &[String],
        exclude_glob: &[String],
    ) -> Result<Self, WireError> {
        let compile = |globs: &[String]| -> Result<Vec<Pattern>, WireError> {
            globs
                .iter()
                .map(|glob| Pattern::new(glob).map_err(|_| WireError::InvalidPattern))
                .collect()
        };
        Ok(Self {
            recursive,
            include: compile(include_glob)?,
            exclude: compile(exclude_glob)?,
        })
    }

    /// An empty include list selects everything; any exclude match drops the file.
    fn selects(&self, relative: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|glob| glob.matches(relative)))
            && !self.exclude.iter().any(|glob| glob.matches(relative))
    }
}

/// The compiled search side of one sed request. The replacement is written
/// literally, byte for byte, with no `$1` or `$name` expansion.
pub(super) struct Matcher {
    regex: Regex,
    replacement: String,
    first_only: bool,
}

impl Matcher {
    fn new(
        pattern: &str,
        replacement: &str,
        regex: bool,
        ignore_case: bool,
        first_only: bool,
    ) -> Result<Self, WireError> {
        // The pinned `regex: false` mode is the same engine on an escaped
        // pattern, so literal and regex search share one code path.
        let pattern = if regex {
            pattern.to_owned()
        } else {
            regex::escape(pattern)
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(ignore_case)
            .build()
            .map_err(|_| WireError::InvalidPattern)?;
        Ok(Self {
            regex,
            replacement: replacement.to_owned(),
            first_only,
        })
    }

    /// The rewritten text and how many occurrences were replaced, or `None` when
    /// the result would exceed the per-file byte budget.
    fn apply(&self, text: &str) -> Option<(String, u64)> {
        let mut out = String::with_capacity(text.len());
        let (mut last, mut count) = (0, 0);
        let first = if self.first_only { 1 } else { usize::MAX };
        for found in self.regex.find_iter(text).take(first) {
            out.push_str(&text[last..found.start()]);
            out.push_str(&self.replacement);
            last = found.end();
            count += 1;
            if out.len() as u64 + (text.len() - last) as u64 > FILE_LIMIT {
                return None;
            }
        }
        out.push_str(&text[last..]);
        Some((out, count))
    }
}

/// One regular file the walk selected: the descriptor that names it and the
/// sandbox path a result reports.
struct Located<'a> {
    directory: BorrowedFd<'a>,
    name: &'a CStr,
    guest: &'a str,
}

/// One walk in progress: the shared selection and the visited-entry budget.
struct Walker<'a> {
    selector: &'a Selector,
    visited: usize,
    visit: &'a mut dyn FnMut(Located<'_>) -> Result<bool, WireError>,
}

impl Walker<'_> {
    /// Visit one directory's entries in name order, descending when the selection
    /// is recursive. Reports whether the entry budget cut the walk short.
    fn descend(
        &mut self,
        directory: BorrowedFd,
        relative: &str,
        guest: &str,
    ) -> Result<bool, WireError> {
        let mut entries = names(directory)?;
        entries.sort();
        for name in entries {
            if self.visited == ENTRY_LIMIT {
                // One more entry exists, so the walk really was cut short.
                return Ok(true);
            }
            self.visited += 1;
            let child = cstring(&name)?;
            let (child_relative, child_guest) = (join(relative, &name), join(guest, &name));
            let metadata = match describe(directory, &child) {
                Ok(metadata) => metadata,
                Err(error) if skippable(error) => continue,
                Err(error) => return Err(error),
            };
            match kind(metadata.st_mode) {
                // A symlinked directory is described, never entered, and a
                // non-recursive selection does not descend at all.
                EntryKind::Directory if self.selector.recursive => {
                    let opened = match open_beneath_nofollow(directory, &child) {
                        Ok(opened) => opened,
                        Err(error) if skippable(error) => continue,
                        Err(error) => return Err(error),
                    };
                    if self.descend(opened.as_fd(), &child_relative, &child_guest)? {
                        return Ok(true);
                    }
                }
                EntryKind::File if self.selector.selects(&child_relative) => {
                    let file = Located {
                        directory,
                        name: &child,
                        guest: &child_guest,
                    };
                    if !(self.visit)(file)? {
                        return Ok(false);
                    }
                }
                // Symlinks, pipes, devices, and sockets are never opened.
                _ => {}
            }
        }
        Ok(false)
    }
}

impl Workspace {
    /// Search every selected regular file under `path` with `pattern`.
    pub(super) fn grep(
        &self,
        path: &str,
        pattern: &str,
        selector: &Selector,
        ignore_case: bool,
        max_matches: u64,
        max_line_bytes: u64,
    ) -> Result<FileResponse, WireError> {
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(ignore_case)
            .build()
            .map_err(|_| WireError::InvalidPattern)?;
        let limit = max_matches.min(MATCH_LIMIT) as usize;
        let line_limit = max_line_bytes.min(LINE_LIMIT) as usize;
        let (mut matches, mut cut) = (Vec::new(), false);
        let walked = self.walk(path, selector, &mut |file| {
            // A file that cannot be read, or is over the byte budget, is skipped:
            // one unreadable entry must not hide every other match.
            let Ok(Some(bytes)) = read_bounded(file.directory, file.name) else {
                return Ok(true);
            };
            // Bytes that are not UTF-8 are searched lossily rather than skipped, so
            // a mostly-text file with one bad byte still reports its matches and
            // only the undecodable sequences become replacement characters.
            for (index, line) in String::from_utf8_lossy(&bytes).lines().enumerate() {
                if !regex.is_match(line) {
                    continue;
                }
                if matches.len() == limit {
                    cut = true;
                    return Ok(false);
                }
                matches.push(GrepMatch {
                    path: file.guest.to_owned(),
                    line: index as u64 + 1,
                    content: cut_line(line, line_limit),
                });
            }
            Ok(true)
        })?;
        Ok(FileResponse::Grep {
            matches,
            truncated: cut || walked,
        })
    }

    /// Rewrite every selected regular file under `path`. A file the helper cannot
    /// rewrite is that file's own outcome, so the reply still describes the rest.
    pub(super) fn sed(
        &self,
        path: &str,
        selector: &Selector,
        matcher: &Matcher,
    ) -> Result<FileResponse, WireError> {
        let mut results = Vec::new();
        // sed's result has no truncation field, so the walk stops at the entry
        // budget with the files it already rewrote.
        self.walk(path, selector, &mut |file| {
            results.push(replace(file.directory, file.name, file.guest, matcher));
            Ok(true)
        })?;
        Ok(sed_response(results))
    }

    /// Rewrite the exact files a request names, each with its own outcome.
    pub(super) fn sed_files(
        &self,
        files: &[String],
        matcher: &Matcher,
    ) -> Result<FileResponse, WireError> {
        let mut results = Vec::new();
        // `fs::sed` has no truncation field, so an over-budget explicit list is
        // refused rather than silently shortened.
        if files.len() > ENTRY_LIMIT {
            return Err(WireError::InvalidRequest);
        }
        for path in files {
            match self.split(path, false) {
                Ok((parent, name)) => results.push(replace(parent.as_fd(), &name, path, matcher)),
                Err(_) => results.push(failed(path)),
            }
        }
        Ok(sed_response(results))
    }

    /// Visit every selected regular file under `path` in name order, stopping when
    /// `visit` returns `false`. Reports whether the entry budget cut the walk. A
    /// path that is not a directory is visited as the one file it names.
    fn walk(
        &self,
        path: &str,
        selector: &Selector,
        visit: &mut dyn FnMut(Located<'_>) -> Result<bool, WireError>,
    ) -> Result<bool, WireError> {
        let relative = self.relative(path)?;
        let guest = self.guest_path(relative);
        let mut walker = Walker {
            selector,
            visited: 0,
            visit,
        };
        if relative.is_empty() {
            // The workspace root itself is not an entry of its own.
            let root = self.directory("")?;
            return walker.descend(root.as_fd(), "", &guest);
        }
        let (parent, name) = self.split(path, false)?;
        match kind(describe(parent.as_fd(), &name)?.st_mode) {
            // A file named outright is searched as itself, without a selector: the
            // caller already chose it.
            EntryKind::File => {
                (walker.visit)(Located {
                    directory: parent.as_fd(),
                    name: &name,
                    guest: &guest,
                })?;
                Ok(false)
            }
            EntryKind::Directory => {
                let opened = open_beneath_nofollow(parent.as_fd(), &name)?;
                walker.descend(opened.as_fd(), relative, &guest)
            }
            // A symlink is refused rather than followed to whatever it names.
            EntryKind::Symlink => Err(WireError::InvalidPath),
            EntryKind::Other => Err(WireError::NotFile),
        }
    }
}

/// Read, rewrite, and atomically publish one file. Every failure is this file's
/// own outcome, so no path, name, or content reaches the request's error.
fn replace(directory: BorrowedFd, name: &CStr, guest: &str, matcher: &Matcher) -> SedFileResult {
    let failed = failed(guest);
    let Ok(metadata) = describe(directory, name) else {
        return failed;
    };
    if kind(metadata.st_mode) != EntryKind::File {
        return failed;
    }
    let Ok(Some(bytes)) = read_bounded(directory, name) else {
        return failed;
    };
    // A file that does not decode as UTF-8 is skipped with no message: a rewrite
    // would change bytes the caller never submitted.
    let Ok(text) = String::from_utf8(bytes) else {
        return failed;
    };
    let Some((replaced, count)) = matcher.apply(&text) else {
        return failed;
    };
    if count > 0 && publish(directory, name, replaced.as_bytes(), metadata.st_mode & 0o7777).is_err()
    {
        return failed;
    }
    SedFileResult {
        path: guest.to_owned(),
        replacements: count,
        success: true,
        error: None,
    }
}

/// One file's outcome when it was not rewritten.
fn failed(path: &str) -> SedFileResult {
    SedFileResult {
        path: path.to_owned(),
        replacements: 0,
        success: false,
        error: None,
    }
}

/// One reply for a set of per-file outcomes.
fn sed_response(results: Vec<SedFileResult>) -> FileResponse {
    let total = results.iter().map(|result| result.replacements).sum();
    FileResponse::Sed {
        results,
        total_replacements: total,
    }
}

/// Publish `bytes` under `name` by staging a fresh temp entry in the same
/// directory and renaming it over the target, so a failed or interrupted
/// replacement leaves the original whole: the only entry that can be short is the
/// helper's own temp, which is then removed.
fn publish(
    directory: BorrowedFd,
    name: &CStr,
    bytes: &[u8],
    mode: libc::mode_t,
) -> Result<(), WireError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..TEMP_ATTEMPTS {
        let counter = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = cstring(&format!(".sandbox-sed-{}-{counter}", std::process::id()))?;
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

/// The whole contents of one regular file, or `None` when it exceeds the per-file
/// budget. The caller describes the entry first, so this only opens a regular
/// file: a blocking open of a named pipe would hang the helper.
fn read_bounded(directory: BorrowedFd, name: &CStr) -> Result<Option<Vec<u8>>, WireError> {
    let opened = open_file_nofollow(directory, name)?;
    let mut bytes = Vec::new();
    std::fs::File::from(opened)
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(classify)?;
    Ok((bytes.len() as u64 <= FILE_LIMIT).then_some(bytes))
}

/// One matched line as the contract reports it: cut to `limit` bytes with a
/// trailing ellipsis when it was longer, never splitting a character.
fn cut_line(line: &str, limit: usize) -> String {
    if line.len() <= limit {
        return line.to_owned();
    }
    let mut end = limit;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ELLIPSIS}", &line[..end])
}

/// One path component below `prefix`, where an empty prefix is the walk root.
fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

/// Whether one entry's failure is skipped instead of failing the request: entry
/// this process may not read, or one that vanished mid-walk, must not hide the
/// rest of the tree.
fn skippable(error: WireError) -> bool {
    matches!(error, WireError::PermissionDenied | WireError::NotFound)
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
