//! Bounded workspace search and replacement through the descriptor-rooted
//! walker. Each case builds a real tree under the platform temp directory and
//! drives the same dispatch the keeper serves, so the `aarch64-linux` package
//! build is where these assertions execute.
#![cfg(target_os = "linux")]

use sandbox_podman::helper::keeper;
use sandbox_podman::helper::workspace::{self, Workspace};
use sandbox_podman::helper_wire::{
    FileRequest, FileResponse, KeeperRequest, KeeperResponse, PROTOCOL_VERSION, Request, Response,
    SedFileResult, WireError, read_response, write_request,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Budget for a walk over a tree holding a named pipe: a blocking open would hang
/// the helper, so the answer has to arrive inside it.
const NON_BLOCKING_BUDGET: Duration = Duration::from_secs(10);

/// More matching lines than the returned-match budget, and more entries than the
/// visited-entry budget.
const MANY_LINES: usize = 1_200;
const BULK_ENTRIES: usize = 4_100;

/// The pinned grep and sed options. A field of type `Option` is one whose
/// contract default is not the type's zero, so a case states only its changes.
#[derive(Default)]
struct Options {
    recursive: Option<bool>,
    ignore_case: bool,
    regex: Option<bool>,
    first_only: bool,
    include_glob: Vec<String>,
    exclude_glob: Vec<String>,
    max_matches: Option<u64>,
    max_line_bytes: Option<u64>,
}

struct Fixture {
    /// The directory holding both the workspace root and its sibling, so a link
    /// inside the root points at something that really exists outside it.
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "sandbox-podman-search-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("root/sub")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        for (path, body) in [
            ("outside/sentinel", "HERE outside\n"),
            ("root/top.txt", "alpha\nBeta HERE\n"),
            ("root/skip.log", "HERE ignored\n"),
            ("root/sub/deep.rs", "fn one() {}\nHERE in depth\n"),
            ("root/sub/keep.txt", "HERE keep\n"),
            ("root/sub/other.rs", "nothing\n"),
        ] {
            fs::write(base.join(path), body).unwrap();
        }
        // A symlinked directory that leaves the workspace, and a symlinked file
        // that would match if either were followed.
        std::os::unix::fs::symlink(base.join("outside"), base.join("root/link-dir")).unwrap();
        std::os::unix::fs::symlink(base.join("outside/sentinel"), base.join("root/link-file"))
            .unwrap();
        mkfifo(&base.join("root/pipe"));

        let base = fs::canonicalize(&base).unwrap();
        Self {
            root: base.join("root"),
            outside: base.join("outside"),
            base,
        }
    }

    /// The guest path a caller would submit for `relative` (which starts with `/`,
    /// or is empty for the walk root).
    fn guest(&self, relative: &str) -> String {
        format!("{}{relative}", self.root.display())
    }

    /// The host path of one workspace entry, for asserting what the kernel did.
    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative.trim_start_matches('/'))
    }

    /// The reported guest path, written the way a case states it.
    fn reported(&self, guest: &str) -> String {
        guest
            .strip_prefix(self.root.to_str().unwrap())
            .unwrap_or(guest)
            .to_owned()
    }

    /// Answer one request through the same dispatch the keeper serves.
    fn run(&self, request: FileRequest) -> Result<FileResponse, WireError> {
        let mut workspace = Some(Workspace::open(self.root.to_str().unwrap()).unwrap());
        match workspace::dispatch(&mut workspace, &request) {
            Response::File(response) => Ok(response),
            Response::Error(error) => Err(error),
            other => panic!("a file request answered {other:?}"),
        }
    }

    fn grep(&self, relative: &str, pattern: &str, options: &Options) -> FileRequest {
        FileRequest::Grep {
            path: self.guest(relative),
            pattern: pattern.to_owned(),
            recursive: options.recursive.unwrap_or(true),
            ignore_case: options.ignore_case,
            include_glob: options.include_glob.clone(),
            exclude_glob: options.exclude_glob.clone(),
            max_matches: options.max_matches.unwrap_or(10_000),
            max_line_bytes: options.max_line_bytes.unwrap_or(4_096),
        }
    }

    fn sed(&self, files: &[&str], path: Option<&str>, options: &Options, edit: (&str, &str)) -> FileRequest {
        FileRequest::Sed {
            files: files.iter().map(|file| self.guest(file)).collect(),
            path: path.map(|root| self.guest(root)),
            recursive: options.recursive.unwrap_or(true),
            include_glob: options.include_glob.clone(),
            exclude_glob: options.exclude_glob.clone(),
            pattern: edit.0.to_owned(),
            replacement: edit.1.to_owned(),
            regex: options.regex.unwrap_or(true),
            first_only: options.first_only,
            ignore_case: options.ignore_case,
        }
    }

    /// The matches as `(path, line, content)` with the sandbox prefix stripped,
    /// plus the truncation flag.
    fn hits(
        &self,
        relative: &str,
        pattern: &str,
        options: &Options,
    ) -> (Vec<(String, u64, String)>, bool) {
        match self.run(self.grep(relative, pattern, options)).unwrap() {
            FileResponse::Grep { matches, truncated } => (
                matches
                    .into_iter()
                    .map(|found| (self.reported(&found.path), found.line, found.content))
                    .collect(),
                truncated,
            ),
            other => panic!("grep answered {other:?}"),
        }
    }

    /// The per-file outcomes as `(path, replacements, success)`, plus the total.
    fn rewrites(&self, request: FileRequest) -> (Vec<(String, u64, bool)>, u64) {
        match self.run(request).unwrap() {
            FileResponse::Sed {
                results,
                total_replacements,
            } => (outcomes(&results, self), total_replacements),
            other => panic!("sed answered {other:?}"),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// The per-file outcomes as `(path, replacements, success)`.
fn outcomes(results: &[SedFileResult], fixture: &Fixture) -> Vec<(String, u64, bool)> {
    results
        .iter()
        .map(|result| {
            (
                fixture.reported(&result.path),
                result.replacements,
                result.success,
            )
        })
        .collect()
}

/// An expected `(path, line, content)` table as the owned values it is compared
/// against, so a case states the whole table as literals.
fn expect_hits(table: &[(&str, u64, &str)]) -> Vec<(String, u64, String)> {
    table
        .iter()
        .map(|(path, line, content)| ((*path).to_owned(), *line, (*content).to_owned()))
        .collect()
}

/// An expected `(path, replacements, success)` table as owned values.
fn expect_outcomes(table: &[(&str, u64, bool)]) -> Vec<(String, u64, bool)> {
    table
        .iter()
        .map(|(path, count, success)| ((*path).to_owned(), *count, *success))
        .collect()
}

fn mkfifo(path: &Path) {
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `name` is a live NUL-terminated path and `mkfifo` only reads it.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o640) }, 0);
}

#[test]
fn grep_reports_exact_matches_across_nested_files() {
    let fixture = Fixture::new();
    let (found, truncated) = fixture.hits("", "HERE", &Options::default());
    assert_eq!(
        found,
        expect_hits(&[
            ("/skip.log", 1, "HERE ignored"),
            ("/sub/deep.rs", 2, "HERE in depth"),
            ("/sub/keep.txt", 1, "HERE keep"),
            ("/top.txt", 2, "Beta HERE"),
        ])
    );
    assert!(!truncated, "nothing in this tree is over a budget");

    // Without `recursive` the request names one file, and only it is read.
    let single = Options {
        recursive: Some(false),
        ..Options::default()
    };
    assert_eq!(
        fixture.hits("/top.txt", "HERE", &single).0,
        expect_hits(&[("/top.txt", 2, "Beta HERE")])
    );
    assert!(fixture.hits("", "needle", &Options::default()).0.is_empty());
}

#[test]
fn grep_honours_case_and_glob_selection() {
    let fixture = Fixture::new();
    let insensitive = Options {
        ignore_case: true,
        ..Options::default()
    };
    assert_eq!(
        fixture.hits("", "beta here", &insensitive).0,
        expect_hits(&[("/top.txt", 2, "Beta HERE")])
    );

    // An include selects on the path relative to the walk root.
    let include = Options {
        include_glob: vec!["**/*.rs".to_owned()],
        ..Options::default()
    };
    assert_eq!(
        fixture.hits("", "HERE", &include).0,
        expect_hits(&[("/sub/deep.rs", 2, "HERE in depth")])
    );

    // An exclude drops one nested file and leaves the rest.
    let exclude = Options {
        exclude_glob: vec!["**/keep.txt".to_owned()],
        ..Options::default()
    };
    assert_eq!(
        fixture.hits("", "HERE", &exclude).0,
        expect_hits(&[
            ("/skip.log", 1, "HERE ignored"),
            ("/sub/deep.rs", 2, "HERE in depth"),
            ("/top.txt", 2, "Beta HERE"),
        ])
    );
}

#[test]
fn grep_cuts_a_long_line_to_the_requested_bytes() {
    let fixture = Fixture::new();
    let long = format!("HERE{}\n", "x".repeat(100));
    fs::write(fixture.path("/long.txt"), &long).unwrap();
    // A carriage-return line ending is stripped along with the line feed.
    fs::write(fixture.path("/crlf.txt"), "HERE crlf\r\n").unwrap();

    let cut = Options {
        max_line_bytes: Some(8),
        ..Options::default()
    };
    assert_eq!(
        fixture.hits("/long.txt", "HERE", &cut).0,
        expect_hits(&[("/long.txt", 1, "HERExxxx\u{2026}")])
    );
    // The default budget returns the line whole, with no ellipsis.
    assert_eq!(
        fixture.hits("/long.txt", "HERE", &Options::default()).0,
        expect_hits(&[("/long.txt", 1, long.trim_end())])
    );
    assert_eq!(
        fixture.hits("/crlf.txt", "HERE", &Options::default()).0,
        expect_hits(&[("/crlf.txt", 1, "HERE crlf")])
    );
}

#[test]
fn grep_reports_truncation_at_the_match_and_entry_bounds() {
    let fixture = Fixture::new();
    fs::write(fixture.path("/many.txt"), "HERE\n".repeat(MANY_LINES)).unwrap();

    // The returned-match budget is the design's 1,000, under the request default.
    let (found, truncated) = fixture.hits("/many.txt", "HERE", &Options::default());
    assert_eq!(found.len(), 1_000);
    assert_eq!(found.last().unwrap().1, 1_000);
    assert!(truncated, "the result was cut at the match budget");

    // A smaller requested budget cuts sooner and still reports the cut.
    let few = Options {
        max_matches: Some(5),
        ..Options::default()
    };
    let (found, truncated) = fixture.hits("/many.txt", "HERE", &few);
    assert_eq!(found.len(), 5);
    assert!(truncated);

    // A flat directory of empty files is cheap to build and exercises the
    // visited-entry budget instead.
    let bulk = fixture.path("/bulk");
    fs::create_dir_all(&bulk).unwrap();
    for index in 0..BULK_ENTRIES {
        fs::write(bulk.join(format!("f{index:04}")), b"").unwrap();
    }
    let (found, truncated) = fixture.hits("/bulk", "HERE", &Options::default());
    assert!(found.is_empty(), "{found:?}");
    assert!(
        truncated,
        "a walk over more entries than the budget must say so"
    );
}

#[test]
fn grep_rejects_an_invalid_pattern_before_reading_anything() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.run(fixture.grep("", "(", &Options::default())).err(),
        Some(WireError::InvalidPattern)
    );
    // A malformed glob is the caller's pattern too, and is refused the same way.
    let bad_glob = Options {
        include_glob: vec!["[".to_owned()],
        ..Options::default()
    };
    assert_eq!(
        fixture.run(fixture.grep("", "HERE", &bad_glob)).err(),
        Some(WireError::InvalidPattern)
    );
    // The pattern is refused before the path is resolved, so nothing is read.
    assert_eq!(
        fixture
            .run(fixture.grep("/missing", "(", &Options::default()))
            .err(),
        Some(WireError::InvalidPattern)
    );
}

#[test]
fn grep_never_follows_a_symlink_or_opens_a_named_pipe() {
    let fixture = Fixture::new();
    let (root, outside) = (
        fixture.root.to_str().unwrap().to_owned(),
        fixture.outside.to_str().unwrap().to_owned(),
    );
    let request = fixture.grep("", "HERE", &Options::default());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let answered =
            match workspace::dispatch(&mut Some(Workspace::open(&root).unwrap()), &request) {
                Response::File(FileResponse::Grep { matches, .. }) => {
                    matches.into_iter().map(|found| found.path).collect::<Vec<_>>()
                }
                other => panic!("grep answered {other:?}"),
            };
        let _ = sender.send(answered);
    });
    let paths = receiver
        .recv_timeout(NON_BLOCKING_BUDGET)
        .expect("a walk over a named pipe blocked the helper");
    assert_eq!(paths.len(), 4, "{paths:?}");
    assert!(
        paths.iter().all(|path| !path.starts_with(&outside)),
        "a followed symlink reported its target"
    );

    // A path that names a link is refused instead of followed, and a path that
    // names a pipe is not a file to search.
    for refused in ["/link-dir", "/link-file"] {
        assert_eq!(
            fixture
                .run(fixture.grep(refused, "HERE", &Options::default()))
                .err(),
            Some(WireError::InvalidPath)
        );
    }
    assert_eq!(
        fixture
            .run(fixture.grep("/pipe", "HERE", &Options::default()))
            .err(),
        Some(WireError::NotFile)
    );
}

#[test]
fn sed_replaces_every_occurrence_and_reports_one_record_per_file() {
    let fixture = Fixture::new();
    // The explicit `files` form rewrites exactly what it names.
    let (results, total) = fixture.rewrites(fixture.sed(
        &["/top.txt", "/sub/deep.rs"],
        None,
        &Options::default(),
        ("HERE", "there"),
    ));
    assert_eq!(
        results,
        expect_outcomes(&[("/top.txt", 1, true), ("/sub/deep.rs", 1, true)])
    );
    assert_eq!(total, 2);
    assert_eq!(
        fs::read(fixture.path("/top.txt")).unwrap(),
        b"alpha\nBeta there\n"
    );
    assert_eq!(
        fs::read(fixture.path("/sub/deep.rs")).unwrap(),
        b"fn one() {}\nthere in depth\n"
    );
    assert_eq!(
        fs::read(fixture.path("/skip.log")).unwrap(),
        b"HERE ignored\n"
    );

    // The walked form reports one record per visited file, including the ones
    // that matched nothing.
    let fixture = Fixture::new();
    let (results, total) =
        fixture.rewrites(fixture.sed(&[], Some(""), &Options::default(), ("HERE", "there")));
    assert_eq!(
        results,
        expect_outcomes(&[
            ("/skip.log", 1, true),
            ("/sub/deep.rs", 1, true),
            ("/sub/keep.txt", 1, true),
            ("/sub/other.rs", 0, true),
            ("/top.txt", 1, true),
        ])
    );
    assert_eq!(total, 4, "the total counts only what was replaced");
    assert_eq!(
        fs::read(fixture.path("/sub/keep.txt")).unwrap(),
        b"there keep\n"
    );
}

#[test]
fn sed_honours_literal_first_only_and_case_options() {
    let fixture = Fixture::new();
    fs::write(fixture.path("/dots.txt"), "a.b a.b\n").unwrap();
    fs::write(fixture.path("/three.txt"), "HERE HERE HERE\n").unwrap();
    fs::write(fixture.path("/case.txt"), "Beta HERE\n").unwrap();

    // `regex: false` searches for the pattern's own characters.
    let literal = Options {
        regex: Some(false),
        ..Options::default()
    };
    let (_, total) = fixture.rewrites(fixture.sed(&["/dots.txt"], None, &literal, (".", "-")));
    assert_eq!(total, 2);
    assert_eq!(fs::read(fixture.path("/dots.txt")).unwrap(), b"a-b a-b\n");

    // `first_only` replaces one occurrence in a file, not one per line.
    let first = Options {
        first_only: true,
        ..Options::default()
    };
    let (_, total) = fixture.rewrites(fixture.sed(&["/three.txt"], None, &first, ("HERE", "there")));
    assert_eq!(total, 1);
    assert_eq!(
        fs::read(fixture.path("/three.txt")).unwrap(),
        b"there HERE HERE\n"
    );

    // `ignore_case` matches case-insensitively and leaves the rest alone.
    let insensitive = Options {
        ignore_case: true,
        ..Options::default()
    };
    let (_, total) =
        fixture.rewrites(fixture.sed(&["/case.txt"], None, &insensitive, ("beta", "gamma")));
    assert_eq!(total, 1);
    assert_eq!(fs::read(fixture.path("/case.txt")).unwrap(), b"gamma HERE\n");
}

#[test]
fn sed_walks_with_globs_and_skips_undecodable_files() {
    let fixture = Fixture::new();
    fs::write(fixture.path("/sub/bin.dat"), b"HERE \xff\n").unwrap();

    // An include limits the walked set to the relative paths it selects.
    let include = Options {
        include_glob: vec!["**/*.rs".to_owned()],
        ..Options::default()
    };
    let (results, total) =
        fixture.rewrites(fixture.sed(&[], Some(""), &include, ("HERE", "there")));
    assert_eq!(
        results,
        expect_outcomes(&[("/sub/deep.rs", 1, true), ("/sub/other.rs", 0, true)])
    );
    assert_eq!(total, 1);
    assert_eq!(
        fs::read(fixture.path("/top.txt")).unwrap(),
        b"alpha\nBeta HERE\n"
    );

    // A file that does not decode as UTF-8 is that file's own failure, and its
    // bytes are not rewritten at all.
    let (results, total) = fixture.rewrites(fixture.sed(
        &[],
        Some("/sub"),
        &Options::default(),
        ("HERE", "there"),
    ));
    assert_eq!(
        results,
        expect_outcomes(&[
            ("/sub/bin.dat", 0, false),
            ("/sub/deep.rs", 0, true),
            ("/sub/keep.txt", 1, true),
            ("/sub/other.rs", 0, true),
        ])
    );
    assert_eq!(total, 1);
    assert_eq!(
        fs::read(fixture.path("/sub/bin.dat")).unwrap(),
        b"HERE \xff\n"
    );
}

#[test]
fn sed_requires_exactly_one_of_files_and_path() {
    let fixture = Fixture::new();
    let both = fixture.sed(
        &["/top.txt"],
        Some("/top.txt"),
        &Options::default(),
        ("HERE", "there"),
    );
    let neither = fixture.sed(&[], None, &Options::default(), ("HERE", "there"));
    // More explicit targets than the walk budget is a rejected request, not a
    // silently shortened list: `fs::sed` has no truncation field to report it.
    let over_budget: Vec<String> = (0..=4_096).map(|i| format!("/f{i}")).collect();
    let targets: Vec<&str> = over_budget.iter().map(String::as_str).collect();
    let too_many = fixture.sed(&targets, None, &Options::default(), ("HERE", "there"));
    for refused in [both, neither, too_many] {
        assert_eq!(fixture.run(refused).err(), Some(WireError::InvalidRequest));
    }

    // An invalid pattern is refused before any file is read or written.
    assert_eq!(
        fixture
            .run(fixture.sed(&[], Some(""), &Options::default(), ("(", "there")))
            .err(),
        Some(WireError::InvalidPattern)
    );
    assert_eq!(
        fs::read(fixture.path("/top.txt")).unwrap(),
        b"alpha\nBeta HERE\n"
    );

    // The walked path is resolved like every other workspace path, and an entry
    // in `files` that is not a regular file is that entry's own outcome.
    assert_eq!(
        fixture
            .run(fixture.sed(
                &[],
                Some("/missing"),
                &Options::default(),
                ("HERE", "there")
            ))
            .err(),
        Some(WireError::NotFound)
    );
    let (results, total) = fixture.rewrites(fixture.sed(
        &["/sub"],
        None,
        &Options::default(),
        ("HERE", "there"),
    ));
    assert_eq!(results, expect_outcomes(&[("/sub", 0, false)]));
    assert_eq!(total, 0);
}

#[test]
fn a_failing_file_is_its_own_outcome_and_keeps_every_byte() {
    // The failure is a size refusal rather than a permission denial: the
    // disposable builder runs the suite as root, where permission bits are
    // advisory, and a cap is the one per-file refusal root cannot bypass.
    let fixture = Fixture::new();
    let oversize = vec![b'H'; 4 * 1024 * 1024 + 1];
    fs::write(fixture.path("/oversize.bin"), &oversize).unwrap();
    fs::write(fixture.path("/open.txt"), "HERE open\n").unwrap();

    let (results, total) =
        fixture.rewrites(fixture.sed(&[], Some(""), &Options::default(), ("HERE", "there")));
    assert_eq!(
        results,
        expect_outcomes(&[
            ("/open.txt", 1, true),
            ("/oversize.bin", 0, false),
            ("/skip.log", 1, true),
            ("/sub/deep.rs", 1, true),
            ("/sub/keep.txt", 1, true),
            ("/sub/other.rs", 0, true),
            ("/top.txt", 1, true),
        ])
    );
    assert_eq!(total, 5, "the oversize file is the only one not rewritten");
    // The refusal is that file's own outcome: it keeps every byte, and the files
    // around it were rewritten.
    assert_eq!(fs::read(fixture.path("/oversize.bin")).unwrap(), oversize);
    assert_eq!(fs::read(fixture.path("/open.txt")).unwrap(), b"there open\n");
}

#[test]
fn keeper_answers_a_following_probe_after_each_search_error() {
    let mut stream = Vec::new();
    for request in [
        // A malformed pattern and a sed with neither selector: each must be
        // answered without consuming a payload frame.
        Request::File(FileRequest::Grep {
            path: "/workspace".to_owned(),
            pattern: "(".to_owned(),
            recursive: true,
            ignore_case: false,
            include_glob: Vec::new(),
            exclude_glob: Vec::new(),
            max_matches: 10,
            max_line_bytes: 4_096,
        }),
        Request::File(FileRequest::Sed {
            files: Vec::new(),
            path: None,
            recursive: true,
            include_glob: Vec::new(),
            exclude_glob: Vec::new(),
            pattern: "needle".to_owned(),
            replacement: "pin".to_owned(),
            regex: true,
            first_only: false,
            ignore_case: false,
        }),
        Request::Keeper(KeeperRequest::Probe),
    ] {
        write_request(&mut stream, &request).unwrap();
    }

    let mut output = Vec::new();
    keeper::run(stream.as_slice(), &mut output).unwrap();

    let mut reply = output.as_slice();
    // Whether this host has a workspace root decides which category each refusal
    // is; either way it is a category, not a session failure.
    for _ in 0..2 {
        assert!(matches!(
            read_response(&mut reply).unwrap(),
            Response::Error(_)
        ));
    }
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        }),
        "the keeper kept serving after every refusal"
    );
    assert!(reply.is_empty(), "keeper emitted trailing bytes");
}
