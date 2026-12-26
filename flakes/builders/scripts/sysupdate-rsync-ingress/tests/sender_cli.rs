use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use sysupdate_rsync_ingress::release::verify_envelope;

const BIN: &str = env!("CARGO_BIN_EXE_sysupdate-rsync-ingress");
const TARGET: &str = "hephaestus";
const VERSION: &str = "26.11.20261204.a9fa3df";
const OTHER_VERSION: &str = "26.11.20261205.0000000";
const DATA_UUID: &str = "b89af7d6-d21f-5872-448a-f32a8c029b5f";
const HASH_UUID: &str = "bf39d530-a8f4-8b1d-8bd3-ee4be99be5d8";
const PEER_ID: &str = "nPeer456";
const PEER_IPV4: &str = "127.0.0.1";
const PORT: &str = "41641";
const RSYNC_USER: &str = "release_uploader";
const ROOT_BYTES: &[u8] = b"root artifact actual bytes";
const VERITY_BYTES: &[u8] = b"verity tree actual bytes";
const UKI_BYTES: &[u8] = b"uki actual bytes";
const PASSWORD_SENTINEL: &str = "s3cret-upload-password-SENTINEL";

const FAKE_RSYNC: &str = r#"#!/bin/sh
dir="$FAKE_RSYNC_DIR"
[ -n "$dir" ] || exit 70
log="$dir/rsync.log"
{
  echo "BEGIN"
  for a in "$@"; do
    printf 'ARG\t%s\n' "$a"
  done
  printf 'ENV_CONNECT\t%s\n' "${RSYNC_CONNECT_PROG-__UNSET__}"
  printf 'ENV_PROXY\t%s\n' "${RSYNC_PROXY-__UNSET__}"
  printf 'ENV_RSH\t%s\n' "${RSYNC_RSH-__UNSET__}"
  printf 'ENV_SHELL\t%s\n' "${RSYNC_SHELL-__UNSET__}"
  printf 'ENV_PASSWORD\t%s\n' "${RSYNC_PASSWORD-__UNSET__}"
  echo "END"
} >> "$log"

is_upload=0
for a in "$@"; do
  case "$a" in
    *::images/*) is_upload=1 ;;
  esac
done

password_arg=""
for a in "$@"; do
  case "$a" in
    --password-file=*) password_arg="${a#--password-file=}" ;;
  esac
done

leak_password() {
  if [ -n "$password_arg" ] && [ -f "$password_arg" ]; then
    cat "$password_arg"
    cat "$password_arg" >&2
  fi
}

if [ "$is_upload" -eq 1 ]; then
  code=0
  if [ -f "$dir/upload_exit" ]; then
    code=$(cat "$dir/upload_exit")
  fi
  if [ "$code" != "0" ]; then
    leak_password
    exit "$code"
  fi
  exit 0
fi

dest=""
for a in "$@"; do
  dest="$a"
done
calls_file="$dir/receipt_calls"
n=0
if [ -f "$calls_file" ]; then
  n=$(cat "$calls_file")
fi
n=$((n + 1))
echo "$n" > "$calls_file"
mode=""
seq="$dir/receipt_sequence"
if [ -f "$seq" ]; then
  mode=$(sed -n "${n}p" "$seq")
  if [ -z "$mode" ]; then
    mode=$(tail -n 1 "$seq")
  fi
fi
case "$mode" in
  exact)
    cp "$(cat "$dir/envelope_src")" "$dest" || exit 1
    exit 0
    ;;
  different)
    cp "$dir/other_receipt" "$dest" || exit 1
    exit 0
    ;;
  symlink)
    ln -s "$(cat "$dir/envelope_src")" "$dest" || exit 1
    exit 0
    ;;
  dir)
    mkdir "$dest" || exit 1
    exit 0
    ;;
  missing)
    exit 23
    ;;
  error:*)
    exit "${mode#error:}"
    ;;
  leakerror:*)
    leak_password
    exit "${mode#leakerror:}"
    ;;
  *)
    echo "unknown receipt mode: $mode" >&2
    exit 71
    ;;
esac
"#;

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        let base = if base.as_os_str().len() <= 60 {
            base
        } else {
            PathBuf::from("/tmp")
        };
        let path = base.join(format!("sri-sender-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    dir: TestDir,
    tmp: PathBuf,
    cert: PathBuf,
    key: PathBuf,
    root: PathBuf,
    verity: PathBuf,
    uki: PathBuf,
    password_file: PathBuf,
    rsync: PathBuf,
    tailscale: PathBuf,
    connect_program: PathBuf,
    envelope_out: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let dir = TestDir::new(label);
        let tmp = dir.join("tmp");
        fs::create_dir_all(&tmp).unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700)).unwrap();
        let (cert, key) = generate_signer(&dir, "release-signer");
        let (root, verity, uki) = write_release(&dir);
        let password_file = dir.join("rsync.password");
        fs::write(&password_file, format!("{PASSWORD_SENTINEL}\n")).unwrap();
        fs::set_permissions(&password_file, fs::Permissions::from_mode(0o600)).unwrap();
        let rsync = dir.join("rsync");
        write_executable(&rsync, FAKE_RSYNC);
        let tailscale = dir.join("tailscale");
        write_executable(&tailscale, "#!/bin/sh\nexit 64\n");
        let connect_program = dir.join("sysupdate-rsync-ingress-helper");
        write_executable(&connect_program, "#!/bin/sh\nexit 64\n");
        let envelope_out = dir.join("release.der");
        fs::write(dir.join("envelope_src"), path(&envelope_out)).unwrap();
        Self {
            dir,
            tmp,
            cert,
            key,
            root,
            verity,
            uki,
            password_file,
            rsync,
            tailscale,
            connect_program,
            envelope_out,
        }
    }

    fn set_receipt_sequence(&self, lines: &[&str]) {
        let mut content = lines.join("\n");
        content.push('\n');
        fs::write(self.dir.join("receipt_sequence"), content).unwrap();
    }

    fn set_upload_exit(&self, code: u8) {
        fs::write(self.dir.join("upload_exit"), code.to_string()).unwrap();
    }

    fn write_other_receipt_flipped(&self) {
        let seed = self.dir.join("seed.der");
        let sign = Command::new(BIN)
            .args([
                "sign",
                "--target",
                TARGET,
                "--version",
                VERSION,
                "--root",
                &path(&self.root),
                "--verity",
                &path(&self.verity),
                "--uki",
                &path(&self.uki),
                "--cert",
                &path(&self.cert),
                "--key",
                &path(&self.key),
                "--out",
                &path(&seed),
            ])
            .output()
            .expect("run sign");
        assert!(
            sign.status.success(),
            "seed sign failed: {}",
            String::from_utf8_lossy(&sign.stderr)
        );
        let envelope = fs::read(&seed).unwrap();
        let mut other = envelope.clone();
        let last = other.last_mut().expect("non-empty envelope");
        *last ^= 0xff;
        fs::write(self.dir.join("other_receipt"), other).unwrap();
        fs::remove_file(seed).unwrap();
    }

    fn reset_log(&self) {
        let _ = fs::remove_file(self.dir.join("rsync.log"));
        let _ = fs::remove_file(self.dir.join("receipt_calls"));
    }

    fn log(&self) -> Vec<Invocation> {
        parse_invocations(&self.dir.join("rsync.log"))
    }

    fn run(&self, args: &[String]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("TMPDIR", &self.tmp)
            .env("FAKE_RSYNC_DIR", &self.dir.0)
            .env("RSYNC_PROXY", "http://127.0.0.1:9")
            .env("RSYNC_RSH", "/bin/false")
            .env("RSYNC_SHELL", "/bin/false")
            .env("RSYNC_PASSWORD", "parent-env-password-SENTINEL")
            .env("RSYNC_CONNECT_PROG", "/bin/false")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("run sysupdate-rsync-ingress")
    }

    fn publish_args(&self) -> Vec<String> {
        vec![
            "publish".to_owned(),
            "--target".to_owned(),
            TARGET.to_owned(),
            "--version".to_owned(),
            VERSION.to_owned(),
            "--root".to_owned(),
            path(&self.root),
            "--verity".to_owned(),
            path(&self.verity),
            "--uki".to_owned(),
            path(&self.uki),
            "--cert".to_owned(),
            path(&self.cert),
            "--key".to_owned(),
            path(&self.key),
            "--pinned-cert".to_owned(),
            path(&self.cert),
            "--envelope-out".to_owned(),
            path(&self.envelope_out),
            "--peer-id".to_owned(),
            PEER_ID.to_owned(),
            "--peer-ipv4".to_owned(),
            PEER_IPV4.to_owned(),
            "--port".to_owned(),
            PORT.to_owned(),
            "--rsync-user".to_owned(),
            RSYNC_USER.to_owned(),
            "--password-file".to_owned(),
            path(&self.password_file),
            "--rsync".to_owned(),
            path(&self.rsync),
            "--tailscale".to_owned(),
            path(&self.tailscale),
            "--connect-program".to_owned(),
            path(&self.connect_program),
            "--wait-seconds".to_owned(),
            "1".to_owned(),
        ]
    }

    fn status_args(&self) -> Vec<String> {
        vec![
            "status".to_owned(),
            "--target".to_owned(),
            TARGET.to_owned(),
            "--version".to_owned(),
            VERSION.to_owned(),
            "--envelope".to_owned(),
            path(&self.envelope_out),
            "--pinned-cert".to_owned(),
            path(&self.cert),
            "--peer-id".to_owned(),
            PEER_ID.to_owned(),
            "--peer-ipv4".to_owned(),
            PEER_IPV4.to_owned(),
            "--port".to_owned(),
            PORT.to_owned(),
            "--rsync-user".to_owned(),
            RSYNC_USER.to_owned(),
            "--password-file".to_owned(),
            path(&self.password_file),
            "--rsync".to_owned(),
            path(&self.rsync),
            "--tailscale".to_owned(),
            path(&self.tailscale),
            "--connect-program".to_owned(),
            path(&self.connect_program),
            "--wait-seconds".to_owned(),
            "1".to_owned(),
        ]
    }
}

fn write_executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn path(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn artifact_names() -> [String; 3] {
    [
        format!("nixos_{VERSION}_{DATA_UUID}.root.zst"),
        format!("nixos_{VERSION}_{HASH_UUID}.verity.zst"),
        format!("nixos_{VERSION}.efi.zst"),
    ]
}

fn write_release(dir: &TestDir) -> (PathBuf, PathBuf, PathBuf) {
    let [root_name, verity_name, uki_name] = artifact_names();
    let root = dir.join(&root_name);
    let verity = dir.join(&verity_name);
    let uki = dir.join(&uki_name);
    fs::write(&root, ROOT_BYTES).unwrap();
    fs::write(&verity, VERITY_BYTES).unwrap();
    fs::write(&uki, UKI_BYTES).unwrap();
    (root, verity, uki)
}

fn generate_signer(dir: &TestDir, name: &str) -> (PathBuf, PathBuf) {
    let key = dir.join(&format!("{name}.key"));
    let cert = dir.join(&format!("{name}.cert"));
    let output = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            key.to_str().unwrap(),
            "-out",
            cert.to_str().unwrap(),
            "-subj",
            &format!("/CN={name}"),
            "-days",
            "365",
        ])
        .output()
        .expect("run openssl req");
    assert!(
        output.status.success(),
        "openssl req failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (cert, key)
}

fn hex_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn quote(token: &str) -> String {
    format!("'{}'", token.replace('\'', "'\\''"))
}

fn expected_connect(helper: &str, tailscale: &str, purpose: &str) -> String {
    [
        helper,
        "connect",
        "--tailscale",
        tailscale,
        "--peer-id",
        PEER_ID,
        "--peer-ipv4",
        PEER_IPV4,
        "--port",
        PORT,
        "--purpose",
        purpose,
    ]
    .iter()
    .map(|token| quote(token))
    .collect::<Vec<_>>()
    .join(" ")
}

#[derive(Debug)]
struct Invocation {
    args: Vec<String>,
    env_connect: String,
    env_proxy: String,
    env_rsh: String,
    env_shell: String,
    env_password: String,
}

fn parse_invocations(log_path: &Path) -> Vec<Invocation> {
    let Ok(content) = fs::read_to_string(log_path) else {
        return Vec::new();
    };
    let mut invocations = Vec::new();
    let mut current: Option<Invocation> = None;
    for line in content.lines() {
        match line {
            "BEGIN" => {
                current = Some(Invocation {
                    args: Vec::new(),
                    env_connect: String::new(),
                    env_proxy: String::new(),
                    env_rsh: String::new(),
                    env_shell: String::new(),
                    env_password: String::new(),
                });
            }
            "END" => {
                if let Some(invocation) = current.take() {
                    invocations.push(invocation);
                }
            }
            other => {
                let (field, value) = other.split_once('\t').unwrap_or((other, ""));
                let invocation = current.as_mut().expect("log line outside invocation");
                match field {
                    "ARG" => invocation.args.push(value.to_owned()),
                    "ENV_CONNECT" => invocation.env_connect = value.to_owned(),
                    "ENV_PROXY" => invocation.env_proxy = value.to_owned(),
                    "ENV_RSH" => invocation.env_rsh = value.to_owned(),
                    "ENV_SHELL" => invocation.env_shell = value.to_owned(),
                    "ENV_PASSWORD" => invocation.env_password = value.to_owned(),
                    other => panic!("unexpected log field {other}"),
                }
            }
        }
    }
    invocations
}

fn assert_no_sentinel(output: &Output) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    for needle in [PASSWORD_SENTINEL, "parent-env-password-SENTINEL"] {
        assert!(
            !stdout.contains(needle),
            "credential leaked in stdout: {stdout}"
        );
        assert!(
            !stderr.contains(needle),
            "credential leaked in stderr: {stderr}"
        );
    }
}

fn assert_tmp_clean(fixture: &Fixture) {
    let entries: Vec<_> = fs::read_dir(&fixture.tmp)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        entries.is_empty(),
        "private receipt temp state was not cleaned: {entries:?}"
    );
}

fn assert_no_forbidden_upload_options(invocation: &Invocation) {
    for arg in &invocation.args {
        for forbidden in [
            "--delete",
            "--inplace",
            "--remove-source-files",
            "--temp-dir",
            "--partial-dir",
            "--links",
            "--recursive",
            "-a",
            "-r",
            "--relative",
            "--files-from",
            "--rsync-path",
            "-e",
        ] {
            assert!(
                !arg.starts_with(forbidden),
                "upload used forbidden option {arg}: {:?}",
                invocation.args
            );
        }
    }
}

#[test]
fn publish_uploads_guarded_and_confirms_the_exact_receipt() {
    let fixture = Fixture::new("publish-ok");
    fixture.set_receipt_sequence(&["exact"]);

    let output = fixture.run(&fixture.publish_args());
    assert!(
        output.status.success(),
        "publish failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_no_sentinel(&output);

    let envelope = fs::read(&fixture.envelope_out).expect("envelope persisted");
    assert!(envelope.len() <= 5000);
    let digest = hex_digest(&envelope);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("accepted"), "{stdout}");
    assert!(stdout.contains(VERSION), "{stdout}");
    assert!(stdout.contains(&digest), "{stdout}");

    let verified =
        verify_envelope(&envelope, &fixture.cert, TARGET).expect("persisted envelope verifies");
    assert_eq!(verified.manifest().version(), VERSION);
    assert_eq!(verified.envelope_sha256().to_hex(), digest);

    let invocations = fixture.log();
    assert_eq!(invocations.len(), 2, "{invocations:?}");
    let upload = &invocations[0];
    let receipt = &invocations[1];

    assert_no_forbidden_upload_options(upload);
    assert!(
        upload
            .args
            .contains(&format!("--early-input={}", path(&fixture.envelope_out))),
        "upload missing early-input envelope: {:?}",
        upload.args
    );
    assert!(
        upload
            .args
            .contains(&format!("--password-file={}", path(&fixture.password_file))),
        "upload missing password file: {:?}",
        upload.args
    );
    for artifact in [&fixture.root, &fixture.verity, &fixture.uki] {
        assert!(
            upload.args.contains(&path(artifact)),
            "upload missing artifact {}: {:?}",
            artifact.display(),
            upload.args
        );
    }
    assert_eq!(
        upload.args.last().map(String::as_str),
        Some(format!("{RSYNC_USER}@{PEER_IPV4}::images/").as_str())
    );
    assert_eq!(
        upload.env_connect,
        expected_connect(
            &path(&fixture.connect_program),
            &path(&fixture.tailscale),
            "upload"
        )
    );
    for value in [
        &upload.env_proxy,
        &upload.env_rsh,
        &upload.env_shell,
        &upload.env_password,
    ] {
        assert_eq!(value, "__UNSET__");
    }

    assert!(
        !receipt
            .args
            .iter()
            .any(|arg| arg.starts_with("--early-input")),
        "receipt fetch must not send envelope input: {:?}",
        receipt.args
    );
    assert_eq!(
        receipt.args.first().map(String::as_str),
        Some(format!("--password-file={}", path(&fixture.password_file)).as_str())
    );
    assert_eq!(
        receipt.args.get(1).map(String::as_str),
        Some(format!("{RSYNC_USER}@{PEER_IPV4}::accepted/{VERSION}.der").as_str())
    );
    let destination = receipt.args.last().expect("receipt destination");
    assert!(
        Path::new(destination).starts_with(&fixture.tmp),
        "receipt destination must be the private temp dir: {destination}"
    );
    assert_eq!(
        receipt.env_connect,
        expected_connect(
            &path(&fixture.connect_program),
            &path(&fixture.tailscale),
            "receipt"
        )
    );
    for value in [
        &receipt.env_proxy,
        &receipt.env_rsh,
        &receipt.env_shell,
        &receipt.env_password,
    ] {
        assert_eq!(value, "__UNSET__");
    }
    assert_tmp_clean(&fixture);
}

#[test]
fn publish_is_unconfirmed_when_upload_exits_zero_without_matching_receipt() {
    let fixture = Fixture::new("publish-missing");
    fixture.set_receipt_sequence(&["missing"]);

    let started = Instant::now();
    let output = fixture.run(&fixture.publish_args());
    let elapsed = started.elapsed();
    assert!(!output.status.success(), "missing receipt must not succeed");
    assert!(output.stdout.is_empty(), "no success output expected");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unconfirmed"), "{stderr}");
    assert!(stderr.contains("stage=receipt"), "{stderr}");
    assert!(stderr.contains(VERSION), "{stderr}");
    assert_no_sentinel(&output);
    assert!(
        elapsed >= Duration::from_millis(800),
        "bounded wait should be honored, elapsed={elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "bounded wait should stay bounded, elapsed={elapsed:?}"
    );
    assert!(
        fixture.envelope_out.is_file(),
        "envelope must be kept for retry"
    );

    let invocations = fixture.log();
    assert!(
        invocations
            .iter()
            .filter(|invocation| invocation.args.iter().any(|arg| arg.contains("::images/")))
            .count()
            == 1,
        "upload should run once: {invocations:?}"
    );
    let receipt_attempts = invocations
        .iter()
        .filter(|invocation| {
            invocation
                .args
                .iter()
                .any(|arg| arg.contains("::accepted/"))
        })
        .count();
    assert!(
        receipt_attempts >= 2,
        "receipt fetch should retry within the bounded wait: {receipt_attempts}"
    );
    assert_tmp_clean(&fixture);
}

#[test]
fn publish_rejects_mismatched_or_non_regular_receipts() {
    for mode in ["different", "symlink", "dir"] {
        let fixture = Fixture::new(&format!("publish-{mode}"));
        if mode == "different" {
            fixture.write_other_receipt_flipped();
        }
        fixture.set_receipt_sequence(&[mode]);
        let output = fixture.run(&fixture.publish_args());
        assert!(
            !output.status.success(),
            "mode {mode} must not confirm acceptance"
        );
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("unconfirmed"), "{mode}: {stderr}");
        assert_no_sentinel(&output);
        assert_tmp_clean(&fixture);
    }
}

#[test]
fn publish_confirms_after_a_delayed_matching_receipt() {
    let fixture = Fixture::new("publish-delayed");
    fixture.set_receipt_sequence(&["missing", "exact"]);
    let mut args = fixture.publish_args();
    let wait_index = args.iter().position(|arg| arg == "--wait-seconds").unwrap();
    args[wait_index + 1] = "2".to_owned();

    let output = fixture.run(&args);
    assert!(
        output.status.success(),
        "delayed exact receipt should confirm: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope = fs::read(&fixture.envelope_out).unwrap();
    let digest = hex_digest(&envelope);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(VERSION), "{stdout}");
    assert!(stdout.contains(&digest), "{stdout}");
    let calls: usize = fs::read_to_string(fixture.dir.join("receipt_calls"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(
        fixture
            .log()
            .iter()
            .filter(|invocation| {
                invocation
                    .args
                    .iter()
                    .any(|arg| arg.contains("::accepted/"))
            })
            .count(),
        2
    );
    assert_tmp_clean(&fixture);
}

#[test]
fn publish_reports_upload_failure_without_leaking_credentials() {
    let fixture = Fixture::new("publish-upload-fail");
    fixture.set_upload_exit(5);
    fixture.set_receipt_sequence(&["exact"]);

    let output = fixture.run(&fixture.publish_args());
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("stage=upload"), "{stderr}");
    assert!(stderr.contains(VERSION), "{stderr}");
    assert!(stderr.contains("5"), "{stderr}");
    assert_no_sentinel(&output);
    let invocations = fixture.log();
    assert_eq!(
        invocations.len(),
        1,
        "upload failure must not fetch receipt: {invocations:?}"
    );
    assert!(
        fixture.envelope_out.is_file(),
        "envelope persisted before upload"
    );
    assert_tmp_clean(&fixture);
}

#[test]
fn publish_reports_receipt_fetch_auth_failure_without_leaking_credentials() {
    let fixture = Fixture::new("publish-receipt-auth");
    fixture.set_receipt_sequence(&["leakerror:5"]);

    let output = fixture.run(&fixture.publish_args());
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unconfirmed"), "{stderr}");
    assert!(stderr.contains("stage=receipt"), "{stderr}");
    assert!(stderr.contains(VERSION), "{stderr}");
    assert!(stderr.contains("5"), "{stderr}");
    assert_no_sentinel(&output);
    let invocations = fixture.log();
    assert_eq!(invocations.len(), 2, "{invocations:?}");
    assert_tmp_clean(&fixture);
}

#[test]
fn status_retry_fetches_only_the_receipt_for_an_existing_envelope() {
    let fixture = Fixture::new("status-ok");
    fixture.set_receipt_sequence(&["exact"]);
    let publish = fixture.run(&fixture.publish_args());
    assert!(
        publish.status.success(),
        "initial publish failed: {}",
        String::from_utf8_lossy(&publish.stderr)
    );
    let envelope_before = fs::read(&fixture.envelope_out).unwrap();
    let digest = hex_digest(&envelope_before);

    // Make the envelope read-only and make any accidental upload fail.
    fs::set_permissions(&fixture.envelope_out, fs::Permissions::from_mode(0o444)).unwrap();
    fixture.reset_log();
    fixture.set_upload_exit(5);
    fixture.set_receipt_sequence(&["exact"]);

    let status = fixture.run(&fixture.status_args());
    assert!(
        status.status.success(),
        "status retry failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    assert_no_sentinel(&status);
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(stdout.contains("accepted"), "{stdout}");
    assert!(stdout.contains(VERSION), "{stdout}");
    assert!(stdout.contains(&digest), "{stdout}");
    assert_eq!(
        fs::read(&fixture.envelope_out).unwrap(),
        envelope_before,
        "status must not rewrite the exact envelope"
    );

    let invocations = fixture.log();
    assert_eq!(invocations.len(), 1, "{invocations:?}");
    let fetch = &invocations[0];
    assert!(
        fetch
            .args
            .iter()
            .all(|arg| !arg.contains("::images/") && !arg.starts_with("--early-input")),
        "status must not upload or re-send the envelope: {:?}",
        fetch.args
    );
    assert!(
        fetch
            .args
            .iter()
            .any(|arg| arg == &format!("{RSYNC_USER}@{PEER_IPV4}::accepted/{VERSION}.der")),
        "{:?}",
        fetch.args
    );
    assert_eq!(
        fetch.env_connect,
        expected_connect(
            &path(&fixture.connect_program),
            &path(&fixture.tailscale),
            "receipt"
        )
    );
    assert_tmp_clean(&fixture);
}

#[test]
fn status_retry_is_unconfirmed_for_missing_or_different_receipts() {
    for (label, mode) in [("missing", "missing"), ("different", "different")] {
        let fixture = Fixture::new(&format!("status-{label}"));
        fixture.set_receipt_sequence(&["exact"]);
        let publish = fixture.run(&fixture.publish_args());
        assert!(publish.status.success());
        let envelope_before = fs::read(&fixture.envelope_out).unwrap();
        if mode == "different" {
            fixture.write_other_receipt_flipped();
        }
        fixture.reset_log();
        fixture.set_receipt_sequence(&[mode]);

        let status = fixture.run(&fixture.status_args());
        assert!(
            !status.status.success(),
            "status mode {mode} must not confirm"
        );
        assert!(status.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&status.stderr);
        assert!(stderr.contains("unconfirmed"), "{stderr}");
        assert!(stderr.contains("stage=receipt"), "{stderr}");
        assert!(stderr.contains(VERSION), "{stderr}");
        assert_no_sentinel(&status);
        assert_eq!(
            fs::read(&fixture.envelope_out).unwrap(),
            envelope_before,
            "status must preserve the envelope"
        );
        assert_tmp_clean(&fixture);
    }
}

#[test]
fn status_rejects_envelope_version_mismatch_without_fetching() {
    let fixture = Fixture::new("status-version");
    fixture.set_receipt_sequence(&["exact"]);
    let publish = fixture.run(&fixture.publish_args());
    assert!(publish.status.success());
    fixture.reset_log();

    let mut args = fixture.status_args();
    let version_index = args.iter().position(|arg| arg == "--version").unwrap();
    args[version_index + 1] = OTHER_VERSION.to_owned();
    let status = fixture.run(&args);
    assert!(!status.status.success());
    let stderr = String::from_utf8_lossy(&status.stderr);
    assert!(stderr.contains("stage="), "{stderr}");
    assert!(
        fixture.log().is_empty(),
        "no receipt fetch for mismatched version"
    );
    assert_tmp_clean(&fixture);
}

#[test]
fn rejects_invalid_configuration_and_inputs_before_contacting_rsync() {
    // Existing envelope output must not be overwritten.
    let fixture = Fixture::new("invalid-envelope-exists");
    fs::write(&fixture.envelope_out, b"keep existing envelope").unwrap();
    let output = fixture.run(&fixture.publish_args());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("stage=envelope"), "{stderr}");
    assert!(stderr.contains("refusing to overwrite"), "{stderr}");
    assert_eq!(
        fs::read(&fixture.envelope_out).unwrap(),
        b"keep existing envelope"
    );
    assert!(fixture.log().is_empty());

    // Missing artifact.
    let fixture = Fixture::new("invalid-missing-artifact");
    fs::remove_file(&fixture.uki).unwrap();
    let output = fixture.run(&fixture.publish_args());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("stage=signing"), "{stderr}");
    assert!(!fixture.envelope_out.exists());
    assert!(fixture.log().is_empty());

    // Symlink artifact is not a regular file.
    let fixture = Fixture::new("invalid-symlink-artifact");
    let real_root = fixture.dir.join("real-root");
    fs::rename(&fixture.root, &real_root).unwrap();
    symlink(&real_root, &fixture.root).unwrap();
    let output = fixture.run(&fixture.publish_args());
    assert!(!output.status.success());
    assert!(!fixture.envelope_out.exists());
    assert!(fixture.log().is_empty());

    // Missing signing key.
    let fixture = Fixture::new("invalid-key");
    fs::remove_file(&fixture.key).unwrap();
    let output = fixture.run(&fixture.publish_args());
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("stage=signing"), "{stderr}");
    assert!(!fixture.envelope_out.exists());
    assert!(fixture.log().is_empty());

    // Missing pinned certificate.
    let fixture = Fixture::new("invalid-pinned");
    let mut args = fixture.publish_args();
    let pinned_index = args.iter().position(|arg| arg == "--pinned-cert").unwrap();
    args[pinned_index + 1] = path(&fixture.dir.join("missing.pem"));
    let output = fixture.run(&args);
    assert!(!output.status.success());
    assert!(!fixture.envelope_out.exists());
    assert!(fixture.log().is_empty());

    // Missing password file.
    let fixture = Fixture::new("invalid-password-file");
    let mut args = fixture.publish_args();
    let password_index = args
        .iter()
        .position(|arg| arg == "--password-file")
        .unwrap();
    args[password_index + 1] = path(&fixture.dir.join("missing.password"));
    let output = fixture.run(&args);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("stage=config"), "{stderr}");
    assert!(!fixture.envelope_out.exists());
    assert!(fixture.log().is_empty());

    // Injected rsync user, peer id, target, and version tokens.
    let invalid_cases: &[(&str, &str, &str)] = &[
        ("--rsync-user", "bad;user", "rsync-user"),
        ("--rsync-user", "user@evil", "rsync-user-at"),
        ("--peer-id", "nPeer;touch", "peer-id"),
        ("--target", "../bad", "target"),
        ("--version", "26..bad", "version"),
    ];
    for (flag, value, label) in invalid_cases {
        let fixture = Fixture::new(&format!("invalid-{label}"));
        let mut args = fixture.publish_args();
        let index = args.iter().position(|arg| arg == flag).unwrap();
        args[index + 1] = (*value).to_owned();
        let output = fixture.run(&args);
        assert!(!output.status.success(), "{flag}={value} must be rejected");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let expected_stage = if *flag == "--rsync-user" || *flag == "--peer-id" {
            "stage=config"
        } else {
            "stage=signing"
        };
        assert!(stderr.contains(expected_stage), "{flag}={value}: {stderr}");
        assert!(!fixture.envelope_out.exists(), "{flag}={value}");
        assert!(fixture.log().is_empty(), "{flag}={value}");
        assert_no_sentinel(&output);
    }

    // Unbounded or invalid waits are rejected.
    let fixture = Fixture::new("invalid-wait");
    for wait in ["0", "3601", "nope"] {
        let mut args = fixture.publish_args();
        let index = args.iter().position(|arg| arg == "--wait-seconds").unwrap();
        args[index + 1] = wait.to_owned();
        let output = fixture.run(&args);
        assert_eq!(output.status.code(), Some(2), "wait={wait}");
        assert!(fixture.log().is_empty(), "wait={wait}");
    }

    // Missing status envelope.
    let fixture = Fixture::new("invalid-status-envelope");
    let output = fixture.run(&fixture.status_args());
    assert!(!output.status.success());
    assert!(fixture.log().is_empty());
}

#[test]
fn connect_program_is_quoted_and_argv_safe() {
    let fixture = Fixture::new("quoting");
    fixture.set_receipt_sequence(&["exact"]);
    let quoted_helper = fixture.dir.join("fake connect'helper");
    write_executable(&quoted_helper, "#!/bin/sh\nexit 64\n");
    let mut args = fixture.publish_args();
    let index = args
        .iter()
        .position(|arg| arg == "--connect-program")
        .unwrap();
    args[index + 1] = path(&quoted_helper);

    let output = fixture.run(&args);
    assert!(
        output.status.success(),
        "publish failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let invocations = fixture.log();
    assert_eq!(invocations.len(), 2);
    for (purpose, invocation) in [("upload", &invocations[0]), ("receipt", &invocations[1])] {
        assert_eq!(
            invocation.env_connect,
            expected_connect(&path(&quoted_helper), &path(&fixture.tailscale), purpose)
        );
        assert!(
            invocation
                .env_connect
                .starts_with(&format!("{} 'connect'", quote(&path(&quoted_helper)))),
            "{}",
            invocation.env_connect
        );
    }
}

#[test]
fn help_documents_publish_and_status() {
    let output = Command::new(BIN).arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "publish",
        "status",
        "--envelope-out",
        "--envelope",
        "--pinned-cert",
        "--rsync-user",
        "--password-file",
        "--wait-seconds",
        "--connect-program",
        "accepted/<version>.der",
        "unconfirmed",
    ] {
        assert!(stdout.contains(needle), "help missing {needle}: {stdout}");
    }
}
