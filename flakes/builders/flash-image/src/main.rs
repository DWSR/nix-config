use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;

const VERSION: &str = "0.1.0";
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
const POLL_TIMEOUT: Duration = Duration::from_secs(900);
const POLL_INTERVAL: Duration = Duration::from_secs(2);

fn main() {
    if let Err(err) = run() {
        eprintln!("flash-image: error: {err}");
        std::process::exit(1);
    }
}

fn usage() -> String {
    format!(
        "flash-image {VERSION}\n\
Flash a system image from the controlling host to a live installer host.\n\
\n\
Usage:\n\
  flash-image --ssh <user@host> --image <path> --device <remote-device-path>\n\
\n\
Options:\n\
  --ssh <dest>     SSH destination of the live installer (for example nixos@192.168.1.227)\n\
  --image <path>   local zstd-compressed or raw image to copy to the live installer\n\
  --device <path>  whole target disk in the live environment (for example /dev/disk/by-id/...)\n\
  -h, --help       show this help\n\
  -V, --version    show version\n\
\n\
Run on the controlling host. The image is copied to /var/tmp on the live\n\
installer in a background systemd transient service and removed after a\n\
successful flash. The flash runs detached on the live installer, so a broken\n\
SSH connection leaves the disk write running rather than interrupting dd.\n\
The live installer must have the hephaestus layout: ESP partition 1 and LUKS2\n\
state partition 6. The image carries the first-boot sops-nix age key\n\
credential on its ESP; no sops key is passed over SSH or stored on the live\n\
installer disk.\n"
    )
}

struct HostArgs {
    ssh: String,
    image: PathBuf,
    device: String,
}

enum ParsedArgs {
    Help,
    Version,
    Run(HostArgs),
}

fn parse_args(args: &[String]) -> Result<ParsedArgs> {
    let mut ssh = None;
    let mut image = None;
    let mut device = None;
    let mut i = 0;

    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "-h" | "--help" => return Ok(ParsedArgs::Help),
            "-V" | "--version" => return Ok(ParsedArgs::Version),
            _ => {}
        }

        let (name, inline_value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (arg.as_str(), None),
        };
        if !matches!(name, "--ssh" | "--image" | "--device") {
            return Err(format!("unknown argument `{arg}` (try --help)"));
        }

        let value = if let Some(value) = inline_value {
            value.to_string()
        } else {
            i += 1;
            if i >= args.len() {
                return Err(format!("{name} requires a value"));
            }
            args[i].clone()
        };
        if value.is_empty() {
            return Err(format!("{name} must not be empty"));
        }

        let slot = match name {
            "--ssh" => &mut ssh,
            "--image" => &mut image,
            "--device" => &mut device,
            _ => unreachable!(),
        };
        if slot.replace(value).is_some() {
            return Err(format!("{name} specified more than once"));
        }
        i += 1;
    }

    let ssh = ssh.ok_or_else(|| "missing required --ssh".to_string())?;
    if ssh.starts_with('-') || ssh.chars().any(char::is_whitespace) {
        return Err(format!(
            "--ssh must be an SSH destination such as user@host, got `{ssh}`"
        ));
    }
    Ok(ParsedArgs::Run(HostArgs {
        ssh,
        image: PathBuf::from(image.ok_or_else(|| "missing required --image".to_string())?),
        device: device.ok_or_else(|| "missing required --device".to_string())?,
    }))
}

fn run() -> Result<()> {
    let args = parse_args(&env::args().skip(1).collect::<Vec<_>>())?;
    let args = match args {
        ParsedArgs::Help => {
            print!("{}", usage());
            return Ok(());
        }
        ParsedArgs::Version => {
            println!("flash-image {VERSION}");
            return Ok(());
        }
        ParsedArgs::Run(args) => args,
    };

    let image = canonical_regular_file(&args.image, "image")?;
    let meta = fs::metadata(&image)
        .map_err(|err| format!("cannot stat image {}: {err}", image.display()))?;
    let is_zstd = has_zstd_magic(&image)?;
    let image_sha = sha256_file(&image)?;
    let stage = stage_path(&image_sha, is_zstd);
    let status_path = format!(
        "/run/flash-image-{}.status",
        job_id(&image_sha, &args.device)
    );
    let unit = format!("flash-image-{}", job_id(&image_sha, &args.device));

    eprintln!(
        "flash-image: image {} ({} bytes, sha256 {})",
        image.display(),
        meta.len(),
        image_sha
    );
    eprintln!("flash-image: checking remote live installer {}", args.ssh);
    run_remote_checked(
        &args.ssh,
        &preflight_remote_script(&args.device, is_zstd),
        "remote preflight",
    )?;

    let ready = run_remote_capture(
        &args.ssh,
        &format!(
            "set -euo pipefail\nif [ -f {stage_q} ] && [ \"$(sha256sum {stage_q} | awk '{{print $1}}')\" = {sha_q} ]; then echo ready; else echo missing; fi\n",
            stage_q = shell_quote(&stage),
            sha_q = shell_quote(&image_sha),
        ),
    )?;
    if ready.trim() == "ready" {
        eprintln!("flash-image: staged image already present at {stage}");
    } else {
        eprintln!("flash-image: copying image to live installer at {stage}");
        let needed_kib = meta.len().div_ceil(1024) + 64 * 1024;
        run_remote_upload(
            &args.ssh,
            &upload_remote_script(&stage, &image_sha, needed_kib),
            &image,
            "copy image to live installer",
        )?;
        eprintln!("flash-image: image copied and checksum verified on live installer");
    }

    match run_detached_flash(
        &args.ssh,
        &unit,
        &status_path,
        &args.device,
        &stage,
        &image_sha,
        is_zstd,
    )? {
        FlashOutcome::AlreadyComplete => {
            println!(
                "flash-image: image was already flashed to {} on {}",
                args.device, args.ssh
            );
            return Ok(());
        }
        FlashOutcome::Success => {
            println!(
                "flash-image: successfully flashed {} to {} on {}",
                image.display(),
                args.device,
                args.ssh
            );
            return Ok(());
        }
    }
}

fn stage_path(sha: &str, is_zstd: bool) -> String {
    if is_zstd {
        format!("/var/tmp/flash-image-{sha}.img.zst")
    } else {
        format!("/var/tmp/flash-image-{sha}.img")
    }
}

fn fnv1a64(data: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn job_id(image_sha: &str, device: &str) -> String {
    let device_hash = fnv1a64(device.as_bytes());
    format!("{}-{:016x}", &image_sha[..16], device_hash)
}

fn canonical_regular_file(path: &Path, label: &str) -> Result<PathBuf> {
    let canonical = fs::canonicalize(path)
        .map_err(|err| format!("cannot resolve {label} {}: {err}", path.display()))?;
    let meta = fs::metadata(&canonical)
        .map_err(|err| format!("cannot stat {label} {}: {err}", canonical.display()))?;
    if !meta.is_file() {
        return Err(format!(
            "{label} is not a regular file: {}",
            canonical.display()
        ));
    }
    if meta.len() == 0 {
        return Err(format!("{label} is empty: {}", canonical.display()));
    }
    Ok(canonical)
}

fn has_zstd_magic(path: &Path) -> Result<bool> {
    let mut file =
        File::open(path).map_err(|err| format!("cannot open image {}: {err}", path.display()))?;
    let mut magic = [0u8; 4];
    let mut read = 0;
    while read < magic.len() {
        let n = file
            .read(&mut magic[read..])
            .map_err(|err| format!("cannot read image {}: {err}", path.display()))?;
        if n == 0 {
            break;
        }
        read += n;
    }
    if read != magic.len() {
        return Err(format!(
            "image {} is too short to contain a zstd header",
            path.display()
        ));
    }
    Ok(magic == ZSTD_MAGIC)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut errors = Vec::new();
    for (program, args) in [("sha256sum", &[][..]), ("shasum", &["-a", "256"][..])] {
        let output = match Command::new(program)
            .args(args)
            .arg(path)
            .stdin(Stdio::null())
            .output()
        {
            Ok(output) => output,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("{program} not found"));
                continue;
            }
            Err(err) => return Err(format!("failed to run {program}: {err}")),
        };
        if !output.status.success() {
            errors.push(format!(
                "{program} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let token = text.split_whitespace().next().unwrap_or("");
        if let Some(sha) = parse_sha256(token) {
            return Ok(sha);
        }
        errors.push(format!("{program} produced an invalid SHA-256: {token}"));
    }
    Err(format!(
        "could not compute SHA-256 of {}: {}",
        path.display(),
        errors.join("; ")
    ))
}

fn parse_sha256(value: &str) -> Option<String> {
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(value.to_ascii_lowercase())
    } else {
        None
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

const DEVICE_CHECK_TEMPLATE: &str = r#"device=@DEVICE@
if ! dev=$(readlink -f -- "$device" 2>/dev/null); then
  fail "cannot resolve remote device: $device"
fi
[ -b "$dev" ] || fail "remote device is not a block device: $dev"
disk=$(basename "$dev")
[ -d "/sys/class/block/$disk" ] || fail "cannot find remote sysfs entry for $dev"
[ ! -e "/sys/class/block/$disk/partition" ] || fail "remote device must be a whole disk, not a partition: $dev"
ro=$(cat "/sys/class/block/$disk/ro" 2>/dev/null || true)
[ "$ro" = "0" ] || fail "remote device is read-only: $dev"
if [ -d "/sys/class/block/$disk/holders" ] && [ -n "$(ls -A "/sys/class/block/$disk/holders" 2>/dev/null)" ]; then
  fail "remote device is held by another device-mapper or loop user: $dev"
fi
if [ -d "/sys/block/$disk" ]; then
  for part in /sys/block/"$disk"/*; do
    [ -f "$part/partition" ] || continue
    if [ -d "$part/holders" ] && [ -n "$(ls -A "$part/holders" 2>/dev/null)" ]; then
      fail "remote target partition $(basename "$part") is in use"
    fi
  done
fi
mounted=$(lsblk -nrpo MOUNTPOINTS "$dev" | tr -d '[:space:]')
[ -z "$mounted" ] || fail "remote target disk has mounted filesystems: $dev"
if awk 'NR > 1 { print $1 }' /proc/swaps | grep -Eq "^/dev/${disk}(p?[0-9]+)?$"; then
  fail "remote target disk is used as swap: $dev"
fi
"#;

fn device_check_snippet(device: &str) -> String {
    DEVICE_CHECK_TEMPLATE.replace("@DEVICE@", &shell_quote(device))
}

fn preflight_remote_script(device: &str, is_zstd: bool) -> String {
    let template = r#"set -euo pipefail
export PATH=/run/wrappers/bin:/run/current-system/sw/bin:/usr/bin:/bin:$PATH
fail() {
  echo "flash-image: $*" >&2
  exit 1
}
sudo -n true || fail "passwordless sudo is required in the live environment"
for tool in sha256sum df lsblk blockdev udevadm systemctl partprobe @EXTRA_TOOL@; do
  command -v "$tool" >/dev/null 2>&1 || fail "required tool not found in live environment: $tool"
done
@DEVICE_CHECK@echo "flash-image: remote preflight passed for $dev" >&2
"#;
    template
        .replace("@EXTRA_TOOL@", if is_zstd { "zstd" } else { "" })
        .replace("@DEVICE_CHECK@", &device_check_snippet(device))
}

fn upload_remote_script(stage: &str, sha: &str, needed_kib: u64) -> String {
    let template = r#"set -euo pipefail
export PATH=/run/wrappers/bin:/run/current-system/sw/bin:/usr/bin:/bin:$PATH
fail() {
  echo "flash-image: $*" >&2
  exit 1
}
stage=@STAGE@
tmp="$stage.part"
expected=@SHA@
avail=$(df -Pk /var/tmp | awk 'NR == 2 { print $4 }')
[ "$avail" -ge @NEEDED@ ] || fail "not enough free space in /var/tmp: need ${needed_kib} KiB more, available ${avail} KiB"
trap 'rm -f "$tmp"' EXIT
mkdir -p /var/tmp
cat > "$tmp"
sync
actual=$(sha256sum "$tmp" | awk '{ print $1 }')
[ "$actual" = "$expected" ] || fail "copied image SHA-256 mismatch: expected $expected, got $actual"
mv -f "$tmp" "$stage"
sync
echo "flash-image: copied image to $stage" >&2
"#;
    template
        .replace("@STAGE@", &shell_quote(stage))
        .replace("@SHA@", &shell_quote(sha))
        .replace("@NEEDED@", &needed_kib.to_string())
}

fn flash_remote_script(
    device: &str,
    stage: &str,
    sha: &str,
    status: &str,
    is_zstd: bool,
) -> String {
    let stream = if is_zstd {
        "zstd -dc \"$stage\" | dd of=\"$dev\" bs=4M iflag=fullblock conv=fsync status=progress"
    } else {
        "dd if=\"$stage\" of=\"$dev\" bs=4M iflag=fullblock conv=fsync status=progress"
    };
    let template = r#"set -euo pipefail
export PATH=/run/wrappers/bin:/run/current-system/sw/bin:/usr/bin:/bin:$PATH
fail() {
  echo "flash-image: $*" >&2
  exit 1
}
status=@STATUS@
finish() {
  rc=$?
  trap - EXIT
  set +e
  printf '%s\n' "$rc" > "$status.tmp"
  chmod 0644 "$status.tmp"
  mv -f "$status.tmp" "$status"
  exit "$rc"
}
trap finish EXIT
@DEVICE_CHECK@stage=@STAGE@
expected=@SHA@
[ -f "$stage" ] || fail "staged image missing: $stage"
actual=$(sha256sum "$stage" | awk '{ print $1 }')
[ "$actual" = "$expected" ] || fail "staged image checksum mismatch: expected $expected, got $actual"
echo "flash-image: writing staged image to $dev" >&2
@STREAM@
sync
if ! blockdev --rereadpt "$dev"; then
  partprobe "$dev" || fail "cannot reread partition table on $dev"
fi
udevadm settle --timeout=30
rm -f -- "$stage"
sync
echo "flash-image: flash complete on $dev" >&2
"#;
    template
        .replace("@STATUS@", &shell_quote(status))
        .replace("@DEVICE_CHECK@", &device_check_snippet(device))
        .replace("@STAGE@", &shell_quote(stage))
        .replace("@SHA@", &shell_quote(sha))
        .replace("@STREAM@", stream)
}

fn launch_remote_script(
    unit: &str,
    status: &str,
    device: &str,
    stage: &str,
    sha: &str,
    is_zstd: bool,
) -> String {
    let inner = flash_remote_script(device, stage, sha, status, is_zstd);
    format!(
        "set -euo pipefail\nexport PATH=/run/wrappers/bin:/run/current-system/sw/bin:/usr/bin:/bin:$PATH\nsudo -n rm -f {status_q} {status_tmp_q}\nsudo -n systemd-run --unit={unit_q} --collect --description={desc_q} --property=Type=oneshot --property=StandardOutput=journal --property=StandardError=journal --no-block /run/current-system/sw/bin/bash -c {inner_q}\n",
        status_q = shell_quote(status),
        status_tmp_q = shell_quote(&format!("{status}.tmp")),
        unit_q = shell_quote(unit),
        desc_q = shell_quote("flash-image remote disk write"),
        inner_q = shell_quote(&inner),
    )
}

fn launch_remote_flash(
    ssh: &str,
    unit: &str,
    status: &str,
    device: &str,
    stage: &str,
    sha: &str,
    is_zstd: bool,
) -> Result<()> {
    let outer = launch_remote_script(unit, status, device, stage, sha, is_zstd);
    run_remote_checked(ssh, &outer, "start detached remote flash job")
}

fn read_status_remote(ssh: &str, status: &str) -> Result<Option<i32>> {
    let script = format!(
        "set -euo pipefail\nif [ -f {status_q} ]; then cat {status_q}; else echo pending; fi\n",
        status_q = shell_quote(status),
    );
    let out = run_remote_capture(ssh, &script)?;
    let text = out.trim();
    if text == "pending" {
        return Ok(None);
    }
    text.parse::<i32>()
        .map(Some)
        .map_err(|_| format!("invalid remote flash status `{text}`"))
}

fn query_unit_remote(ssh: &str, unit: &str) -> Result<UnitState> {
    let script = format!(
        "set -euo pipefail\nif ! output=$(systemctl show -p LoadState -p ActiveState -p SubState -p Result {unit_q}.service 2>/dev/null); then output='LoadState=not-found'; fi\nprintf '%s\\n' \"$output\"\n",
        unit_q = shell_quote(unit),
    );
    let out = run_remote_capture(ssh, &script)?;
    parse_unit_state(&out)
}

fn parse_unit_state(text: &str) -> Result<UnitState> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.to_string(), value.to_string());
        }
    }
    let load = map
        .get("LoadState")
        .cloned()
        .ok_or_else(|| format!("systemctl show output missing LoadState: {text:?}"))?;
    Ok(UnitState {
        load,
        active: map.get("ActiveState").cloned().unwrap_or_default(),
        sub: map.get("SubState").cloned().unwrap_or_default(),
        result: map.get("Result").cloned().unwrap_or_default(),
    })
}

#[derive(Debug, PartialEq, Eq)]
struct UnitState {
    load: String,
    active: String,
    sub: String,
    result: String,
}

#[derive(Debug, PartialEq, Eq)]
enum UnitClass {
    Absent,
    Running,
    Success,
}

fn classify_unit(state: &UnitState) -> Result<UnitClass> {
    if state.load == "not-found" || state.load.is_empty() {
        return Ok(UnitClass::Absent);
    }
    if state.active == "active" && (state.sub == "running" || state.sub == "start") {
        return Ok(UnitClass::Running);
    }
    if state.active == "activating" || state.active == "deactivating" {
        return Ok(UnitClass::Running);
    }
    if state.active == "active" && state.sub == "exited" && state.result == "success" {
        return Ok(UnitClass::Success);
    }
    if state.active == "inactive" && state.result == "success" {
        return Ok(UnitClass::Success);
    }
    Err(format!(
        "remote systemd unit {} ended in unexpected state",
        format_state(state)
    ))
}

fn format_state(state: &UnitState) -> String {
    format!(
        "LoadState={} ActiveState={} SubState={} Result={}",
        state.load, state.active, state.sub, state.result
    )
}

enum FlashOutcome {
    AlreadyComplete,
    Success,
}

fn run_detached_flash(
    ssh: &str,
    unit: &str,
    status: &str,
    device: &str,
    stage: &str,
    sha: &str,
    is_zstd: bool,
) -> Result<FlashOutcome> {
    let deadline = Instant::now() + POLL_TIMEOUT;
    let existing = retry_remote("reading remote flash status", deadline, || {
        read_status_remote(ssh, status)
    })?;
    match existing {
        Some(0) => return Ok(FlashOutcome::AlreadyComplete),
        Some(code) => {
            eprintln!(
                "flash-image: discarding previous failed remote flash status ({code}); retrying"
            );
            let script = format!(
                "set -euo pipefail\nsudo -n rm -f {status_q} {status_tmp_q}\n",
                status_q = shell_quote(status),
                status_tmp_q = shell_quote(&format!("{status}.tmp")),
            );
            run_remote_checked(ssh, &script, "clear stale remote flash status")?;
        }
        None => {}
    }

    let mut need_launch = true;
    if existing.is_none() {
        let state = retry_remote("querying remote flash unit", deadline, || {
            query_unit_remote(ssh, unit)
        })?;
        match classify_unit(&state) {
            Ok(UnitClass::Running) => {
                eprintln!("flash-image: attaching to existing remote flash job {unit}");
                need_launch = false;
            }
            Ok(UnitClass::Absent) | Ok(UnitClass::Success) => {}
            Err(_) => {
                // A collected failed unit can still be cleaned up; reset then launch.
                let script = format!(
                    "set -euo pipefail\nsudo -n systemctl reset-failed {unit_q}.service 2>/dev/null || true\nsudo -n systemctl stop {unit_q}.service 2>/dev/null || true\n",
                    unit_q = shell_quote(unit),
                );
                run_remote_checked(ssh, &script, "clean stale remote flash unit")?;
            }
        }
    }

    if need_launch {
        eprintln!("flash-image: starting detached remote flash job {unit}");
        if let Err(err) = launch_remote_flash(ssh, unit, status, device, stage, sha, is_zstd) {
            eprintln!("flash-image: SSH error while starting remote job (will verify): {err}");
        }
    }

    let mut last_warning = false;
    loop {
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for remote flash job {unit}.service; it may still be running on {ssh}. Inspect with: ssh {ssh} systemctl status {unit}.service"
            ));
        }
        let status_result = read_status_remote(ssh, status);
        match status_result {
            Ok(Some(0)) => {
                println!("flash-image: remote flash job {unit} completed successfully");
                return Ok(FlashOutcome::Success);
            }
            Ok(Some(code)) => {
                let journal = fetch_journal(ssh, unit).unwrap_or_default();
                if !journal.trim().is_empty() {
                    eprintln!("flash-image: remote flash journal:\n{journal}");
                }
                return Err(format!(
                    "remote flash job {unit} failed with exit code {code} on {ssh}"
                ));
            }
            Ok(None) => {
                last_warning = false;
                match query_unit_remote(ssh, unit) {
                    Ok(state) => {
                        match classify_unit(&state) {
                            Ok(UnitClass::Absent) => {
                                if need_launch {
                                    // systemd-run may have been interrupted before creating the unit;
                                    // retry the detached launch, which is safe because the image hasn't
                                    // been touched yet.
                                    if Instant::now() + POLL_INTERVAL < deadline {
                                        eprintln!("flash-image: remote flash unit not found; retrying launch");
                                        if let Err(err) = launch_remote_flash(
                                            ssh, unit, status, device, stage, sha, is_zstd,
                                        ) {
                                            eprintln!("flash-image: launch retry SSH error: {err}");
                                        }
                                        need_launch = true;
                                    }
                                }
                            }
                            Ok(UnitClass::Running) => {
                                need_launch = false;
                            }
                            Ok(UnitClass::Success) => {}
                            Err(err) => {
                                eprintln!("flash-image: {err}");
                            }
                        }
                    }
                    Err(err) => {
                        if !last_warning {
                            eprintln!(
                                "flash-image: lost SSH connection while polling; remote job continues: {err}"
                            );
                            last_warning = true;
                        }
                    }
                }
            }
            Err(err) => {
                if !last_warning {
                    eprintln!(
                        "flash-image: lost SSH connection while reading status; remote job continues: {err}"
                    );
                    last_warning = true;
                }
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn retry_remote<T>(what: &str, deadline: Instant, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    let mut warned = false;
    loop {
        match f() {
            Ok(value) => return Ok(value),
            Err(err) => {
                if !warned {
                    eprintln!("flash-image: SSH unavailable while {what}; retrying: {err}");
                    warned = true;
                }
                if Instant::now() >= deadline {
                    return Err(format!("timed out while {what}: {err}"));
                }
                thread::sleep(POLL_INTERVAL);
            }
        }
    }
}

fn fetch_journal(ssh: &str, unit: &str) -> Result<String> {
    let script = format!(
        "set -euo pipefail\njournalctl -u {unit_q}.service --no-pager -n 40 2>&1 || true\n",
        unit_q = shell_quote(unit),
    );
    run_remote_capture(ssh, &script)
}

fn remote_command(script: &str) -> String {
    format!("bash -eo pipefail -c {}", shell_quote(script))
}

fn run_remote_checked(ssh: &str, script: &str, what: &str) -> Result<()> {
    let status = Command::new("ssh")
        .arg(ssh)
        .arg(remote_command(script))
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|err| format!("failed to run ssh: {err}"))?;
    if !status.success() {
        return Err(format!("{what} failed with {status}"));
    }
    Ok(())
}

fn run_remote_capture(ssh: &str, script: &str) -> Result<String> {
    let output = Command::new("ssh")
        .arg(ssh)
        .arg(remote_command(script))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run ssh: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "ssh command failed with {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| "remote command output was not valid UTF-8".to_string())
}

fn run_remote_upload(ssh: &str, script: &str, path: &Path, what: &str) -> Result<()> {
    let mut child = Command::new("ssh")
        .arg(ssh)
        .arg(remote_command(script))
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|err| format!("failed to run ssh: {err}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ssh did not expose stdin".to_string())?;
    let mut file = File::open(path)
        .map_err(|err| format!("cannot open local image {}: {err}", path.display()))?;
    let write_result = std::io::copy(&mut file, &mut stdin)
        .map(|_| ())
        .map_err(|err| format!("failed to stream image to ssh: {err}"));
    drop(stdin);
    let status = child
        .wait()
        .map_err(|err| format!("failed to wait for ssh: {err}"))?;
    if !status.success() {
        return Err(format!("{what} failed with {status}"));
    }
    write_result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_valid_arguments() {
        let parsed = parse_args(&args(&[
            "--ssh",
            "nixos@192.168.1.227",
            "--image=/tmp/hephaestus.img.zst",
            "--device",
            "/dev/disk/by-id/ata-test",
        ]))
        .unwrap();
        let ParsedArgs::Run(parsed) = parsed else {
            panic!("expected run arguments");
        };
        assert_eq!(parsed.ssh, "nixos@192.168.1.227");
        assert_eq!(parsed.image, PathBuf::from("/tmp/hephaestus.img.zst"));
        assert_eq!(parsed.device, "/dev/disk/by-id/ata-test");
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse_args(&args(&["--help"])).is_ok());
        assert!(parse_args(&args(&["--version"])).is_ok());
        assert!(parse_args(&args(&["--unknown", "x"])).is_err());
        assert!(parse_args(&args(&[
            "--ssh",
            "-oProxyCommand=x",
            "--image",
            "x",
            "--device",
            "y"
        ]))
        .is_err());
        assert!(parse_args(&args(&["--ssh", "a@b", "--image", "x"])).is_err());
        assert!(parse_args(&args(&[
            "--ssh", "a@b", "--image", "x", "--device", "y", "--image", "z"
        ]))
        .is_err());
    }

    #[test]
    fn quotes_shell_values() {
        assert_eq!(shell_quote("/dev/sda"), "'/dev/sda'");
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn computes_job_id_and_stage_path() {
        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            stage_path(sha, true),
            format!("/var/tmp/flash-image-{sha}.img.zst")
        );
        assert_eq!(
            stage_path(sha, false),
            format!("/var/tmp/flash-image-{sha}.img")
        );
        let a = job_id(sha, "/dev/disk/by-id/ata-a");
        let b = job_id(sha, "/dev/disk/by-id/ata-b");
        assert_eq!(a, job_id(sha, "/dev/disk/by-id/ata-a"));
        assert_ne!(a, b);
        assert!(a.len() < 80);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
    }

    #[test]
    fn validates_sha256() {
        let good = "A".repeat(64);
        assert_eq!(parse_sha256(&good), Some("a".repeat(64)));
        assert!(parse_sha256("abc").is_none());
        assert!(parse_sha256(&"z".repeat(64)).is_none());
    }

    #[test]
    fn builds_remote_scripts_with_safety_checks() {
        let preflight = preflight_remote_script("/dev/disk/by-id/ata-test", true);
        assert!(preflight.contains("sudo -n true"));
        assert!(preflight.contains("sha256sum df lsblk blockdev udevadm systemctl partprobe zstd"));
        assert!(preflight.contains("command -v \"$tool\""));
        assert!(preflight.contains("device='/dev/disk/by-id/ata-test'"));
        assert!(preflight.contains("remote target disk has mounted filesystems"));
        assert!(preflight.contains("remote device must be a whole disk"));

        let upload = upload_remote_script("/var/tmp/x.img.zst", &"a".repeat(64), 65536);
        assert!(upload.contains("avail=$(df -Pk /var/tmp"));
        assert!(upload.contains("cat > \"$tmp\""));
        assert!(upload.contains("SHA-256 mismatch"));
        assert!(upload.contains("mv -f \"$tmp\" \"$stage\""));

        let flash = flash_remote_script(
            "/dev/disk/by-id/ata-test",
            "/var/tmp/x.img.zst",
            &"a".repeat(64),
            "/run/flash-image-test.status",
            true,
        );
        assert!(flash.contains("zstd -dc \"$stage\" | dd of=\"$dev\""));
        assert!(flash.contains("rm -f -- \"$stage\""));
        assert!(flash.contains("trap finish EXIT"));
        assert!(flash.contains("device='/dev/disk/by-id/ata-test'"));
        assert!(flash.contains("stage='/var/tmp/x.img.zst'"));
        assert!(!flash.contains("sudo"));
        assert!(!flash.contains("AGE-SECRET"));
        let launch = launch_remote_script(
            "flash-image-test",
            "/run/flash-image-test.status",
            "/dev/sda",
            "/var/tmp/x.img.zst",
            &"a".repeat(64),
            true,
        );
        assert!(launch.contains("/run/current-system/sw/bin/bash -c"));
        assert!(!launch.contains(" /bin/bash -c"));
    }

    #[test]
    fn remote_scripts_are_valid_bash() {
        let unique = format!(
            "flash-image-bash-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = env::temp_dir().join(unique);
        fs::create_dir(&dir).unwrap();
        let sha = "b".repeat(64);
        let scripts = [
            ("preflight", preflight_remote_script("/dev/sda", true)),
            (
                "upload",
                upload_remote_script("/var/tmp/x.img.zst", &sha, 65536),
            ),
            (
                "flash",
                flash_remote_script(
                    "/dev/sda",
                    "/var/tmp/x.img.zst",
                    &sha,
                    "/run/flash-image-test.status",
                    true,
                ),
            ),
            (
                "launch",
                launch_remote_script(
                    "flash-image-test",
                    "/run/flash-image-test.status",
                    "/dev/sda",
                    "/var/tmp/x.img.zst",
                    &sha,
                    true,
                ),
            ),
        ];
        for (name, script) in scripts {
            let path = dir.join(format!("{name}.sh"));
            fs::write(&path, script).unwrap();
            let output = Command::new("bash").arg("-n").arg(&path).output().unwrap();
            assert!(
                output.status.success(),
                "{name} script failed bash -n: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn detects_zstd_images() {
        let unique = format!(
            "flash-image-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = env::temp_dir().join(unique);
        fs::create_dir(&dir).unwrap();
        let zstd = dir.join("image.zst");
        fs::write(&zstd, ZSTD_MAGIC).unwrap();
        assert!(has_zstd_magic(&zstd).unwrap());
        let raw = dir.join("image.raw");
        fs::write(&raw, b"EFI PART").unwrap();
        assert!(!has_zstd_magic(&raw).unwrap());
        let short = dir.join("short");
        fs::write(&short, b"abc").unwrap();
        assert!(has_zstd_magic(&short).is_err());
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let abc = dir.join("abc");
        fs::write(&abc, b"abc").unwrap();
        assert_eq!(sha256_file(&abc).unwrap(), expected);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_and_classifies_unit_state() {
        let running = parse_unit_state(
            "LoadState=loaded\nActiveState=active\nSubState=running\nResult=success\n",
        )
        .unwrap();
        assert_eq!(classify_unit(&running).unwrap(), UnitClass::Running);
        let success = parse_unit_state(
            "LoadState=loaded\nActiveState=active\nSubState=exited\nResult=success\n",
        )
        .unwrap();
        assert_eq!(classify_unit(&success).unwrap(), UnitClass::Success);
        let absent = parse_unit_state("LoadState=not-found\n").unwrap();
        assert_eq!(classify_unit(&absent).unwrap(), UnitClass::Absent);
        let failed = parse_unit_state(
            "LoadState=loaded\nActiveState=failed\nSubState=failed\nResult=exit-code\n",
        )
        .unwrap();
        assert!(classify_unit(&failed).is_err());
    }
}
