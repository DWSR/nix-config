//! Guest workspace lookups, driven against one descriptor-rooted handle.
//!
//! Every case here is a real filesystem tree under the platform temp directory
//! and the same code the container runs, rooted at that tree instead of at
//! `/workspace`. The implementation is `openat2`-based, so the tree only
//! builds and runs on Linux; the `aarch64-linux` package build is where these
//! assertions execute.
#![cfg(target_os = "linux")]

use sandbox_podman::helper::keeper;
use sandbox_podman::helper::workspace::Workspace;
use sandbox_podman::helper_wire::{
    Entry, EntryKind, FileRequest, FileResponse, KeeperRequest, KeeperResponse, PROTOCOL_VERSION,
    Request, Response, WireError, read_response, write_request,
};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, UNIX_EPOCH};

/// Budget for an operation that must not block on a named pipe.
const NON_BLOCKING_BUDGET: Duration = Duration::from_secs(5);

/// How far a reported mtime may differ from the file's own mtime. The reported
/// value is truncated to milliseconds and the clock is not adjusted, so only a
/// gross mistake (seconds, endianness, the wrong field) exceeds this.
const MTIME_TOLERANCE_MS: i64 = 5_000;

const SMALL_BYTES: &[u8] = b"hello world";
const LARGE_BYTES: usize = 64 * 1024;

struct Fixture {
    root: PathBuf,
    workspace: Workspace,
}

impl Fixture {
    /// Build the tree the assertions describe, then root a workspace handle at
    /// its canonical path. Permissions are set explicitly so the expected mode
    /// bits do not depend on the local umask.
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "sandbox-podman-workspace-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("small"), SMALL_BYTES).unwrap();
        fs::write(root.join("large"), vec![b'x'; LARGE_BYTES]).unwrap();
        fs::write(root.join("sub/inner"), b"inner").unwrap();
        // A symlink to a much larger file: describing it must not follow it.
        std::os::unix::fs::symlink("large", root.join("large-link")).unwrap();
        // A symlinked directory that leaves the workspace entirely.
        std::os::unix::fs::symlink("/tmp", root.join("mount-escape")).unwrap();
        mkfifo(&root.join("pipe"));
        for (path, mode) in [
            (root.join("small"), 0o640),
            (root.join("large"), 0o604),
            (root.join("sub"), 0o750),
        ] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        }

        let root = fs::canonicalize(&root).unwrap();
        let workspace = Workspace::open(root.to_str().unwrap()).unwrap();
        Self { root, workspace }
    }

    /// The guest path a caller would submit for `relative` (which starts with
    /// `/`, or is empty for the root itself).
    fn guest(&self, relative: &str) -> String {
        format!("{}{relative}", self.root.display())
    }

    fn ls(&self, relative: &str) -> Result<Vec<Entry>, WireError> {
        match self.workspace.ls(&self.guest(relative)) {
            Ok(FileResponse::Ls { entries }) => Ok(entries),
            Ok(other) => panic!("ls answered {other:?}"),
            Err(error) => Err(error),
        }
    }

    fn stat(&self, relative: &str) -> Result<Entry, WireError> {
        match self.workspace.stat(&self.guest(relative)) {
            Ok(FileResponse::Stat { entry }) => Ok(entry),
            Ok(other) => panic!("stat answered {other:?}"),
            Err(error) => Err(error),
        }
    }

    /// The mtime of one fixture file as the filesystem reports it.
    fn mtime_ms(&self, relative: &str) -> i64 {
        let modified = fs::metadata(self.guest(relative)).unwrap().modified().unwrap();
        i64::try_from(modified.duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn mkfifo(path: &Path) {
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `name` is a live NUL-terminated path and `mkfifo` only reads it.
    let status = unsafe { libc::mkfifo(name.as_ptr(), 0o640) };
    assert_eq!(status, 0, "{}", std::io::Error::last_os_error());
}

#[test]
fn ls_describes_every_entry_with_metadata_in_name_order() {
    let fixture = Fixture::new();
    let entries = fixture.ls("").unwrap();
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "large",
            "large-link",
            "mount-escape",
            "pipe",
            "small",
            "sub"
        ]
    );

    let kinds: Vec<EntryKind> = entries.iter().map(|entry| entry.kind).collect();
    assert_eq!(
        kinds,
        [
            EntryKind::File,
            EntryKind::Symlink,
            EntryKind::Symlink,
            EntryKind::Other,
            EntryKind::File,
            EntryKind::Directory,
        ]
    );

    let small = entries.iter().find(|entry| entry.name == "small").unwrap();
    assert_eq!(small.size, SMALL_BYTES.len() as u64);
    assert_eq!(small.mode, 0o640);
    let expected = fixture.mtime_ms("/small");
    assert!(
        (small.mtime_ms - expected).abs() < MTIME_TOLERANCE_MS,
        "reported {} for a file with mtime {expected}",
        small.mtime_ms
    );

    let large = entries.iter().find(|entry| entry.name == "large").unwrap();
    assert_eq!(large.size, LARGE_BYTES as u64);
    assert_eq!(large.mode, 0o604);

    let sub = entries.iter().find(|entry| entry.name == "sub").unwrap();
    assert_eq!(sub.mode, 0o750);

    // A nested directory lists only its own children.
    let nested: Vec<String> = fixture
        .ls("/sub")
        .unwrap()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(nested, ["inner"]);

    // The workspace root itself is the one path that is a legal directory.
    assert_eq!(fixture.ls("").unwrap().len(), 6);
}

#[test]
fn stat_describes_files_directories_and_symlinks_without_following_them() {
    let fixture = Fixture::new();

    let small = fixture.stat("/small").unwrap();
    assert_eq!(small.name, "small");
    assert_eq!(small.kind, EntryKind::File);
    assert_eq!(small.size, SMALL_BYTES.len() as u64);
    assert_eq!(small.mode, 0o640);
    let expected = fixture.mtime_ms("/small");
    assert!((small.mtime_ms - expected).abs() < MTIME_TOLERANCE_MS);

    let directory = fixture.stat("/sub").unwrap();
    assert_eq!(directory.name, "sub");
    assert_eq!(directory.kind, EntryKind::Directory);

    // The link's own metadata, not the target's: `large` is far bigger than
    // the seven bytes of the link's target name.
    let link = fixture.stat("/large-link").unwrap();
    assert_eq!(link.name, "large-link");
    assert_eq!(link.kind, EntryKind::Symlink);
    assert_eq!(link.size, "large".len() as u64);
    assert_ne!(link.size, LARGE_BYTES as u64);

    let root = fixture.stat("").unwrap();
    assert_eq!(root.kind, EntryKind::Directory);
    assert_eq!(
        root.name,
        fixture.root.file_name().unwrap().to_str().unwrap()
    );
}

#[test]
fn every_escape_shape_is_rejected_as_an_invalid_path() {
    let fixture = Fixture::new();
    let attempts = [
        // Relative paths never reach the descriptor.
        "../etc/passwd".to_string(),
        "foo/bar".to_string(),
        String::new(),
        // Absolute paths outside the workspace root.
        "/etc/passwd".to_string(),
        "/proc/self/fd/0".to_string(),
        "/proc/self/root/etc/passwd".to_string(),
        // Traversal components, including a trailing one.
        fixture.guest("/../../etc/passwd"),
        fixture.guest("/sub/../.."),
        // An interior symlinked directory that points outside the root, so the
        // descriptor-relative resolution is what refuses it, not a string check.
        fixture.guest("/mount-escape/sub"),
        // Empty components would otherwise be resolved by the kernel.
        fixture.guest("/small//nested"),
        fixture.guest("/small/"),
    ];
    for path in attempts {
        // The handle is driven with the exact path a caller would submit: the
        // fixture's `ls`/`stat` helpers would prefix it a second time.
        assert_eq!(
            fixture.workspace.ls(&path).err(),
            Some(WireError::InvalidPath),
            "ls accepted or misclassified {path:?}"
        );
        assert_eq!(
            fixture.workspace.stat(&path).err(),
            Some(WireError::InvalidPath),
            "stat accepted or misclassified {path:?}"
        );
    }

    // Every rejection is the same category, so one cannot be told apart from
    // another by whether the target happens to exist.
    for path in ["/etc/passwd", "/etc", "/proc", "/nope"] {
        assert_eq!(
            fixture.workspace.stat(path).err(),
            Some(WireError::InvalidPath)
        );
    }
}

#[test]
fn a_symlinked_directory_onto_another_mount_is_never_traversed() {
    let fixture = Fixture::new();
    // `/tmp` exists and is listable, so a followed link would answer with its
    // contents instead of a rejection.
    assert_eq!(
        fixture.ls("/mount-escape").err(),
        Some(WireError::NotDirectory),
        "a symlink is not a directory when it is described without following it"
    );
    assert_eq!(
        fixture.ls("/mount-escape/x").err(),
        Some(WireError::InvalidPath)
    );
    assert_eq!(
        fixture.stat("/mount-escape/x").err(),
        Some(WireError::InvalidPath)
    );

    // `RESOLVE_NO_XDEV` refuses any change of filesystem while resolving, so a
    // nested mount inside the workspace (a tmpfs or bind mount beneath the
    // root) is refused the same way. Creating one needs privileges, so the
    // reachable case here is the link that leaves the descriptor: the
    // kernel-reported `EXDEV` is the refusal both controls produce, and it is
    // reported as an invalid path because nothing "exists" to report instead.
}

#[test]
fn a_named_pipe_is_described_and_never_blocks_the_helper() {
    let fixture = Fixture::new();
    let entries = fixture.ls("").unwrap();
    let pipe = entries.iter().find(|entry| entry.name == "pipe").unwrap();
    assert_eq!(pipe.kind, EntryKind::Other);

    // A blocking open of a pipe without a peer would hang the helper, so the
    // description runs on its own thread and must answer within the budget.
    let (sender, receiver) = mpsc::channel();
    let workspace = Workspace::open(fixture.root.to_str().unwrap()).unwrap();
    let path = fixture.guest("/pipe");
    std::thread::spawn(move || {
        let answer = workspace.stat(&path);
        let _ = sender.send(answer);
    });
    let described = receiver
        .recv_timeout(NON_BLOCKING_BUDGET)
        .expect("describing a named pipe blocked the helper");
    let entry = match described {
        Ok(FileResponse::Stat { entry }) => entry,
        other => panic!("stat answered {other:?}"),
    };
    assert_eq!(entry.kind, EntryKind::Other);
    assert_eq!(entry.name, "pipe");
}

#[test]
fn missing_and_non_directory_paths_are_typed_errors() {
    let fixture = Fixture::new();
    assert_eq!(fixture.ls("/missing").err(), Some(WireError::NotFound));
    assert_eq!(fixture.stat("/missing").err(), Some(WireError::NotFound));
    assert_eq!(
        fixture.ls("/small").err(),
        Some(WireError::NotDirectory),
        "a regular file cannot be listed"
    );

    // Creating the handle validates the root itself, without reopening a path.
    assert_eq!(
        Workspace::open("relative/root").err(),
        Some(WireError::InvalidPath)
    );
    assert_eq!(
        Workspace::open(fixture.guest("/small").as_str()).err(),
        Some(WireError::NotDirectory),
        "a workspace root must be a directory"
    );
}

#[test]
fn keeper_answers_a_file_error_and_keeps_the_stream_in_sync() {
    let mut stream = Vec::new();
    for request in [
        Request::File(FileRequest::Stat {
            path: "/etc/passwd".into(),
        }),
        Request::File(FileRequest::Grep {
            path: "/workspace".into(),
            pattern: "needle".into(),
            literal: true,
            glob: None,
            case_insensitive: false,
            recursive: true,
            max_matches: 10,
            max_entries: 100,
        }),
        Request::Keeper(KeeperRequest::Probe),
    ] {
        write_request(&mut stream, &request).unwrap();
    }

    let mut output = Vec::new();
    keeper::run(stream.as_slice(), &mut output).unwrap();

    let mut reply = output.as_slice();
    // The rejection category depends on whether this host has a workspace
    // root; either way the reply is a category, never a session failure.
    assert!(matches!(
        read_response(&mut reply).unwrap(),
        Response::Error(_)
    ));
    // Requests whose task has not landed still report Unsupported, and none of
    // them consumes a payload frame, so the next request is read from the right
    // offset.
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Error(WireError::Unsupported)
    );
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
    assert!(reply.is_empty(), "keeper emitted trailing bytes");
}
