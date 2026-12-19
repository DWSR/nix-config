//! Guest workspace mutations: directory creation and removal, renames, and
//! mode/ownership changes, through the same descriptor-rooted seam the lookups
//! use. Each case builds a real tree under the platform temp directory instead
//! of `/workspace`, so the `aarch64-linux` package build is where these
//! assertions execute.
#![cfg(target_os = "linux")]

use sandbox_podman::helper::keeper;
use sandbox_podman::helper::workspace::Workspace;
use sandbox_podman::helper_wire::{
    FileRequest, FileResponse, KeeperRequest, KeeperResponse, PROTOCOL_VERSION, Request, Response,
    WireError, read_response, write_request,
};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const SENTINEL: &[u8] = b"outside the workspace";
/// Mode of the sentinel file: a mutation that leaked would change it.
const SENTINEL_MODE: u32 = 0o640;
/// Mode of the fixture's plain file, asserted unchanged where a mutation must
/// not reach it.
const PLAIN_MODE: u32 = 0o640;

struct Fixture {
    /// The directory holding both the workspace root and its sibling, so a link
    /// inside the root can point at something that really exists outside it.
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
    workspace: Workspace,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "sandbox-podman-mutations-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("root/sub")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        fs::write(base.join("outside/sentinel"), SENTINEL).unwrap();
        fs::write(base.join("root/plain"), b"plain").unwrap();
        fs::write(base.join("root/kept"), b"kept").unwrap();
        fs::write(base.join("root/sub/inner"), b"inner").unwrap();
        // A final symlink onto a file inside the root: unlinking it must remove
        // the link, chmod must not follow it.
        std::os::unix::fs::symlink("kept", base.join("root/link")).unwrap();
        // An interior symlinked directory that leaves the workspace entirely.
        std::os::unix::fs::symlink(base.join("outside"), base.join("root/escape")).unwrap();
        for (path, mode) in [
            (base.join("outside/sentinel"), SENTINEL_MODE),
            (base.join("root/plain"), PLAIN_MODE),
            (base.join("root/kept"), 0o644),
            (base.join("root/sub"), 0o750),
        ] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        }

        let base = fs::canonicalize(&base).unwrap();
        let root = base.join("root");
        let outside = base.join("outside");
        let workspace = Workspace::open(root.to_str().unwrap()).unwrap();
        Self {
            base,
            root,
            outside,
            workspace,
        }
    }

    /// The guest path a caller would submit for `relative` (which starts with
    /// `/`, or is empty for the root itself).
    fn guest(&self, relative: &str) -> String {
        format!("{}{relative}", self.root.display())
    }

    /// The host path of one workspace entry, for asserting what the kernel did.
    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative.trim_start_matches('/'))
    }

    fn mkdir(&self, relative: &str, mode: u32, parents: bool) -> Result<FileResponse, WireError> {
        self.workspace.mkdir(&self.guest(relative), mode, parents)
    }

    fn rm(&self, relative: &str, recursive: bool) -> Result<FileResponse, WireError> {
        self.workspace.rm(&self.guest(relative), recursive)
    }

    fn chmod(
        &self,
        relative: &str,
        mode: u32,
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
    ) -> Result<FileResponse, WireError> {
        self.workspace
            .chmod(&self.guest(relative), mode, uid, gid, recursive)
    }

    fn mv(&self, src: &str, dst: &str, overwrite: bool) -> Result<FileResponse, WireError> {
        self.workspace
            .mv(&self.guest(src), &self.guest(dst), overwrite)
    }

    /// The permission bits of one entry, without following a final symlink.
    fn mode(&self, relative: &str) -> u32 {
        fs::symlink_metadata(self.path(relative))
            .unwrap()
            .mode()
            & 0o7777
    }

    fn exists(&self, relative: &str) -> bool {
        fs::symlink_metadata(self.path(relative)).is_ok()
    }

    /// Assert the sibling file outside the workspace is exactly as it was.
    fn sentinel_intact(&self) {
        let sentinel = self.outside.join("sentinel");
        assert_eq!(fs::read(&sentinel).unwrap(), SENTINEL, "the outside file was rewritten");
        assert_eq!(
            fs::metadata(&sentinel).unwrap().mode() & 0o7777,
            SENTINEL_MODE,
            "the outside file's mode was changed"
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A test that left a directory read-only or without its search bit
        // would otherwise fail to clean up its own tree.
        for directory in ["/locked", "/sub", "/sub/deep"] {
            let _ = fs::set_permissions(self.path(directory), fs::Permissions::from_mode(0o755));
        }
        let _ = fs::set_permissions(&self.root, fs::Permissions::from_mode(0o755));
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// The helper's own identity, which a chmod may restate.
fn own_ids() -> (u32, u32) {
    // SAFETY: both calls are argument-free reads of this process's credentials.
    unsafe { (libc::geteuid(), libc::getegid()) }
}

/// Whether the test is running as root, where permission bits are advisory and
/// a denial cannot be produced.
fn privileged() -> bool {
    own_ids().0 == 0
}

#[test]
fn mkdir_without_parents_creates_one_directory_with_the_requested_mode() {
    let fixture = Fixture::new();
    // 0o777 is the shape a umask would narrow, so an exact result proves the
    // requested mode is applied after creation.
    assert_eq!(fixture.mkdir("/made", 0o777, false), Ok(FileResponse::Created));
    assert!(fixture.path("/made").is_dir());
    assert_eq!(fixture.mode("/made"), 0o777);

    assert_eq!(
        fixture.mkdir("/made", 0o777, false),
        Err(WireError::AlreadyExists)
    );
    assert_eq!(
        fixture.mkdir("/absent/child", 0o755, false),
        Err(WireError::NotFound)
    );
    // An existing file or directory is not replaced, and a final symlink is not
    // followed to create under its target.
    assert_eq!(
        fixture.mkdir("/plain", 0o755, false),
        Err(WireError::AlreadyExists)
    );
    assert_eq!(
        fixture.mkdir("/sub", 0o755, false),
        Err(WireError::AlreadyExists)
    );
    assert_eq!(
        fixture.mkdir("/link", 0o755, false),
        Err(WireError::AlreadyExists)
    );
    assert_eq!(fixture.mode("/plain"), PLAIN_MODE);
    fixture.sentinel_intact();
}

#[test]
fn mkdir_with_parents_creates_the_chain_and_is_idempotent() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.mkdir("/a/b/c", 0o700, true),
        Ok(FileResponse::Created)
    );
    assert_eq!(fixture.mode("/a"), 0o755);
    assert_eq!(fixture.mode("/a/b"), 0o755);
    assert_eq!(fixture.mode("/a/b/c"), 0o700);

    // `mkdir -p` on an existing final directory is a success, and it keeps the
    // mode it already had.
    assert_eq!(
        fixture.mkdir("/a/b/c", 0o777, true),
        Ok(FileResponse::Created)
    );
    assert_eq!(fixture.mode("/a/b/c"), 0o700);

    // A chain under an existing parent only creates what is missing.
    assert_eq!(
        fixture.mkdir("/a/b/c/d/e", 0o750, true),
        Ok(FileResponse::Created)
    );
    assert_eq!(fixture.mode("/a/b/c/d"), 0o755);
    assert_eq!(fixture.mode("/a/b/c/d/e"), 0o750);

    // A non-directory component blocks the chain instead of being replaced.
    assert_eq!(
        fixture.mkdir("/plain/x", 0o755, true),
        Err(WireError::NotDirectory)
    );
    assert_eq!(fixture.mode("/plain"), PLAIN_MODE);
}

#[test]
fn rm_unlinks_files_symlinks_and_empty_directories() {
    let fixture = Fixture::new();
    assert_eq!(fixture.rm("/plain", false), Ok(FileResponse::Removed));
    assert!(!fixture.exists("/plain"));

    // A symlink is unlinked; the file it points at is untouched.
    assert_eq!(fixture.rm("/link", false), Ok(FileResponse::Removed));
    assert!(!fixture.exists("/link"));
    assert_eq!(fs::read(fixture.path("/kept")).unwrap(), b"kept");

    fixture.mkdir("/empty", 0o755, false).unwrap();
    assert_eq!(fixture.rm("/empty", false), Ok(FileResponse::Removed));
    assert!(!fixture.exists("/empty"));

    // A non-empty directory needs `recursive`, and the refusal changes nothing.
    assert_eq!(
        fixture.rm("/sub", false),
        Err(WireError::DirectoryNotEmpty)
    );
    assert_eq!(fs::read(fixture.path("/sub/inner")).unwrap(), b"inner");

    assert_eq!(fixture.rm("/missing", false), Err(WireError::NotFound));
    // The workspace root itself is not an entry a caller can remove.
    assert_eq!(fixture.rm("", false), Err(WireError::InvalidPath));
    assert_eq!(fixture.rm("", true), Err(WireError::InvalidPath));
    assert!(fixture.root.is_dir());
    fixture.sentinel_intact();
}

#[test]
fn recursive_removal_never_enters_a_symlinked_directory() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.path("/tree/deep")).unwrap();
    fs::write(fixture.path("/tree/one"), b"one").unwrap();
    fs::write(fixture.path("/tree/deep/two"), b"two").unwrap();
    // One link leaves the tree for a real directory outside the workspace, one
    // points at a directory inside it: both are unlinked, neither is entered.
    std::os::unix::fs::symlink(&fixture.outside, fixture.path("/tree/away")).unwrap();
    std::os::unix::fs::symlink("deep", fixture.path("/tree/deep-link")).unwrap();

    assert_eq!(fixture.rm("/tree", true), Ok(FileResponse::Removed));
    assert!(!fixture.exists("/tree"));
    fixture.sentinel_intact();
    assert!(fixture.outside.is_dir());
}

#[test]
fn chmod_sets_exact_modes_and_counts_the_entries_it_changed() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.chmod("/plain", 0o600, None, None, false),
        Ok(FileResponse::Updated { count: 1 })
    );
    assert_eq!(fixture.mode("/plain"), 0o600);

    fixture.mkdir("/sub/deep", 0o755, false).unwrap();
    assert_eq!(
        fixture.chmod("/sub", 0o711, None, None, false),
        Ok(FileResponse::Updated { count: 1 })
    );
    assert_eq!(fixture.mode("/sub"), 0o711);
    assert_eq!(fixture.mode("/sub/inner"), 0o644, "a single-entry chmod is not recursive");

    // The directory, its file, and the directory inside it.
    assert_eq!(
        fixture.chmod("/sub", 0o700, None, None, true),
        Ok(FileResponse::Updated { count: 3 })
    );
    assert_eq!(fixture.mode("/sub"), 0o700);
    assert_eq!(fixture.mode("/sub/inner"), 0o700);
    assert_eq!(fixture.mode("/sub/deep"), 0o700);

    // A symlink has no mode of its own and is never followed: the link is
    // skipped and the file it points at keeps its mode.
    let kept = fixture.mode("/kept");
    assert_eq!(
        fixture.chmod("/link", 0o600, None, None, true),
        Ok(FileResponse::Updated { count: 0 })
    );
    assert_eq!(fixture.mode("/kept"), kept);
    assert_eq!(fixture.mode("/link"), 0o777, "a symlink's own mode is fixed");
}

#[test]
fn chmod_sets_a_mode_without_directory_search_bits_recursively() {
    let fixture = Fixture::new();
    fixture.mkdir("/sub/deep", 0o755, false).unwrap();
    fs::write(fixture.path("/sub/deep/nested"), b"nested").unwrap();
    // A held descriptor reads a mode back with `fstat` after the search bit is
    // gone from the directory above it.
    let sub = fs::File::open(fixture.path("/sub")).unwrap();
    let deep = fs::File::open(fixture.path("/sub/deep")).unwrap();

    // 0o644 clears the owner's search bit on every directory, so a walk that
    // rewrote a directory before descending into it would lose the tree.
    assert_eq!(
        fixture.chmod("/sub", 0o644, None, None, true),
        Ok(FileResponse::Updated { count: 4 })
    );
    for entry in [&sub, &deep] {
        assert_eq!(entry.metadata().unwrap().mode() & 0o777, 0o644);
    }
}

#[test]
fn recursive_chmod_skips_symlinks_and_leaves_their_targets_alone() {
    let fixture = Fixture::new();
    // A link to a sibling file inside the root, and a link to a directory
    // outside it: neither target is an entry of this tree.
    std::os::unix::fs::symlink("../kept", fixture.path("/sub/internal-link")).unwrap();
    std::os::unix::fs::symlink(&fixture.outside, fixture.path("/sub/escape")).unwrap();
    let kept = fixture.mode("/kept");

    assert_eq!(
        fixture.chmod("/sub", 0o700, None, None, true),
        Ok(FileResponse::Updated { count: 2 })
    );
    assert_eq!(fixture.mode("/sub"), 0o700);
    assert_eq!(fixture.mode("/sub/inner"), 0o700);
    assert_eq!(fixture.mode("/sub/internal-link"), 0o777, "a symlink has no mode to set");
    assert_eq!(fixture.mode("/kept"), kept, "the link's target was rewritten");
    fixture.sentinel_intact();
}

#[test]
fn chmod_accepts_its_own_ownership_and_refuses_another() {
    let fixture = Fixture::new();
    let (uid, gid) = own_ids();
    assert_eq!(
        fixture.chmod("/plain", 0o640, Some(uid), Some(gid), false),
        Ok(FileResponse::Updated { count: 1 })
    );
    assert_eq!(fixture.mode("/plain"), 0o640);

    // A different identity is the ownership policy's rejection, and neither the
    // owner nor the mode of anything changed.
    let other = if uid == 0 { 65_534 } else { uid + 1 };
    assert_eq!(
        fixture.chmod("/plain", 0o777, Some(other), None, false),
        Err(WireError::PermissionDenied)
    );
    assert_eq!(fixture.mode("/plain"), 0o640);
    assert_eq!(fs::metadata(fixture.path("/plain")).unwrap().uid(), uid);
    assert_eq!(
        fixture.chmod("/sub", 0o777, None, Some(other), true),
        Err(WireError::PermissionDenied)
    );
    assert_eq!(fixture.mode("/sub"), 0o750);
    assert_eq!(fixture.mode("/sub/inner"), 0o644);
}

#[test]
fn mv_renames_and_respects_the_overwrite_flag() {
    let fixture = Fixture::new();
    assert_eq!(fixture.mv("/plain", "/renamed", false), Ok(FileResponse::Moved));
    assert!(!fixture.exists("/plain"));
    assert_eq!(fs::read(fixture.path("/renamed")).unwrap(), b"plain");
    assert_eq!(fixture.mode("/renamed"), PLAIN_MODE);

    assert_eq!(fixture.mv("/sub", "/moved", false), Ok(FileResponse::Moved));
    assert_eq!(fs::read(fixture.path("/moved/inner")).unwrap(), b"inner");

    fs::write(fixture.path("/other"), b"other").unwrap();
    // Without `overwrite` an existing destination is refused and both entries
    // are left exactly as they were.
    assert_eq!(
        fixture.mv("/renamed", "/other", false),
        Err(WireError::AlreadyExists)
    );
    assert_eq!(fs::read(fixture.path("/renamed")).unwrap(), b"plain");
    assert_eq!(fs::read(fixture.path("/other")).unwrap(), b"other");

    // With `overwrite` the destination is replaced.
    assert_eq!(
        fixture.mv("/renamed", "/other", true),
        Ok(FileResponse::Moved)
    );
    assert!(!fixture.exists("/renamed"));
    assert_eq!(fs::read(fixture.path("/other")).unwrap(), b"plain");

    // A directory cannot be moved inside itself, in either mode, and nothing
    // moves when it is refused.
    assert_eq!(
        fixture.mv("/moved", "/moved/inside", false),
        Err(WireError::InvalidPath)
    );
    assert_eq!(fs::read(fixture.path("/moved/inner")).unwrap(), b"inner");
    assert!(!fixture.exists("/moved/inside"));

    assert_eq!(fixture.mv("/missing", "/x", false), Err(WireError::NotFound));
    assert_eq!(
        fixture.mv("/other", "/absent/other", false),
        Err(WireError::NotFound)
    );
    fixture.sentinel_intact();
}

#[test]
fn a_mutation_inside_a_read_only_directory_is_denied() {
    let fixture = Fixture::new();
    if privileged() {
        // Running as root defeats the permission bits the case depends on.
        eprintln!("skipping the permission-denial case: this process is privileged");
        return;
    }

    // A file the read-only parent refuses to give up, created before the mode
    // change so the setup itself is not the failure under test.
    fixture.mkdir("/locked", 0o755, false).unwrap();
    fs::write(fixture.path("/locked/file"), b"file").unwrap();
    fs::set_permissions(fixture.path("/locked"), fs::Permissions::from_mode(0o555)).unwrap();

    assert_eq!(
        fixture.mkdir("/locked/child", 0o755, false),
        Err(WireError::PermissionDenied)
    );
    assert_eq!(
        fixture.mv("/plain", "/locked/plain", false),
        Err(WireError::PermissionDenied)
    );
    assert_eq!(
        fixture.rm("/locked/file", false),
        Err(WireError::PermissionDenied)
    );
    assert_eq!(
        fixture.rm("/locked", true),
        Err(WireError::PermissionDenied)
    );
    assert_eq!(fs::read(fixture.path("/locked/file")).unwrap(), b"file");
    assert!(fixture.exists("/plain"));
}

#[test]
fn no_mutation_reaches_beyond_the_workspace() {
    let fixture = Fixture::new();
    let outside = fixture.outside.join("sentinel");
    let attempts = [
        // Relative and unprefixed paths never reach the descriptor.
        "../x".to_string(),
        "x".to_string(),
        // Sandbox-shaped paths that point somewhere else entirely.
        "/workspace/../../x".to_string(),
        fixture.guest("/../../etc/passwd"),
        // A real path outside the root, spelled absolutely.
        outside.display().to_string(),
        fixture.outside.join("x").display().to_string(),
        // Traversal components inside the root's own prefix.
        fixture.guest("/sub/../x"),
        // An interior symlinked directory that leaves the workspace.
        fixture.guest("/escape/sentinel"),
        fixture.guest("/escape/x"),
    ];
    for path in attempts {
        assert_eq!(
            fixture.workspace.mkdir(&path, 0o777, false).err(),
            Some(WireError::InvalidPath),
            "mkdir accepted {path:?}"
        );
        assert_eq!(
            fixture.workspace.mkdir(&path, 0o777, true).err(),
            Some(WireError::InvalidPath),
            "mkdir -p accepted {path:?}"
        );
        assert_eq!(
            fixture.workspace.rm(&path, false).err(),
            Some(WireError::InvalidPath),
            "rm accepted {path:?}"
        );
        assert_eq!(
            fixture.workspace.rm(&path, true).err(),
            Some(WireError::InvalidPath),
            "recursive rm accepted {path:?}"
        );
        assert_eq!(
            fixture.workspace
                .chmod(&path, 0o777, None, None, true)
                .err(),
            Some(WireError::InvalidPath),
            "chmod accepted {path:?}"
        );
        assert_eq!(
            fixture
                .workspace
                .mv(&path, &fixture.guest("/x"), false)
                .err(),
            Some(WireError::InvalidPath),
            "mv accepted {path:?} as a source"
        );
        assert_eq!(
            fixture
                .workspace
                .mv(&fixture.guest("/plain"), &path, true)
                .err(),
            Some(WireError::InvalidPath),
            "mv accepted {path:?} as a destination"
        );
    }

    // Nothing outside the root was touched, and the moves that named it left
    // their source alone.
    fixture.sentinel_intact();
    assert_eq!(fs::read_dir(&fixture.outside).unwrap().count(), 1);
    assert_eq!(fixture.mode("/plain"), PLAIN_MODE);
    assert!(fixture.exists("/plain"));
}

#[test]
fn keeper_answers_a_following_probe_after_each_mutation_error() {
    let mut stream = Vec::new();
    for request in [
        Request::File(FileRequest::Mkdir {
            path: "/etc/staged".into(),
            mode: 0o755,
            parents: false,
        }),
        Request::File(FileRequest::Rm {
            path: "/etc/passwd".into(),
            recursive: true,
        }),
        Request::File(FileRequest::Chmod {
            path: "/etc/passwd".into(),
            mode: 0o777,
            uid: Some(65_534),
            gid: None,
            recursive: true,
        }),
        Request::File(FileRequest::Mv {
            src: "/etc/passwd".into(),
            dst: "/etc/shadow".into(),
            overwrite: true,
        }),
        Request::Keeper(KeeperRequest::Probe),
    ] {
        write_request(&mut stream, &request).unwrap();
    }

    let mut output = Vec::new();
    keeper::run(stream.as_slice(), &mut output).unwrap();

    let mut reply = output.as_slice();
    for _ in 0..4 {
        match read_response(&mut reply).unwrap() {
            // Which category depends on whether this host has a workspace root;
            // either way the reply is a category, never a session failure.
            Response::Error(_) => {}
            other => panic!("a mutation outside the workspace answered {other:?}"),
        }
    }
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
    assert!(reply.is_empty(), "keeper emitted trailing bytes");
}
