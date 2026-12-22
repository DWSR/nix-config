use std::env;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus, Stdio};

const REMOTE_HOST: &str = "lima-mac-builder";
const SCRATCH: &str = "/tmp/mac-builder-deploy";
const DEFAULT_AGE_KEY_REF: &str = "op://Private/sops-age-key-mac-builder/notesPlain";
const DEFAULT_VM_PASSWORD_REF: &str = "op://Private/mac-builder vm password/password";
const NIX_DARWIN_FILTER: &str = r#"
  .nodes.root.inputs.darwin as $node
  | if ($node | type) == "string" then .nodes[$node].locked else error("darwin input is not a direct lock node") end
  | select(.type == "github" and .owner == "LnL7" and .repo == "nix-darwin")
  | .rev
  | select(type == "string" and test("^[0-9a-fA-F]{40}$"))
"#;

const NIX_VOLUME_SCRIPT: &str = r#"set -eu

export SUDO_ASKPASS=/tmp/mac-builder-askpass

if ! grep -qx nix /etc/synthetic.conf >/dev/null 2>&1; then
  sudo -A /usr/bin/ex -u NONE -n /etc/synthetic.conf <<'EOF'
:a
nix
.
:x
EOF
fi

/System/Library/Filesystems/apfs.fs/Contents/Resources/apfs.util -t >/dev/null 2>&1 || true
/System/Library/Filesystems/apfs.fs/Contents/Resources/apfs.util -B >/dev/null 2>&1 || true

if [ ! -d /nix ]; then
  echo "mac-builder-deploy: failed to create the /nix mountpoint" >&2
  exit 1
fi

if ! /usr/sbin/diskutil info -plist "Nix Store" >/dev/null 2>&1; then
  root_disk="$(/usr/sbin/diskutil info -plist / | /usr/bin/plutil -extract ParentWholeDisk raw -)"
  sudo -A /usr/sbin/diskutil apfs addVolume "$root_disk" APFS "Nix Store" -nomount >/dev/null
fi

if [ "$(/usr/sbin/diskutil info -plist "Nix Store" | /usr/bin/plutil -extract GlobalPermissionsEnabled raw - 2>/dev/null || true)" != "true" ]; then
  sudo -A /usr/sbin/diskutil enableOwnership "Nix Store" >/dev/null 2>&1 || true
fi

sudo -A /usr/bin/install -d -m 0755 -o root -g wheel /usr/local/libexec

cat <<'MOUNT' | sudo -A /usr/bin/tee /usr/local/libexec/mac-builder-mount-nix >/dev/null
#!/bin/sh
set -eu

label="Nix Store"
mountpoint=/nix

i=0
while ! /usr/sbin/diskutil info -plist "$label" >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -ge 60 ] && exit 1
  sleep 1
done

uuid="$(/usr/sbin/diskutil info -plist "$label" | /usr/bin/plutil -extract VolumeUUID raw -)"

current="$(/usr/sbin/diskutil info -plist "$mountpoint" 2>/dev/null | /usr/bin/plutil -extract VolumeUUID raw - 2>/dev/null || true)"
[ "$current" = "$uuid" ] && exit 0

/usr/sbin/diskutil unmount force "$uuid" >/dev/null 2>&1 || true
dev="$(/usr/sbin/diskutil info -plist "$uuid" | /usr/bin/plutil -extract DeviceNode raw -)"
exec /sbin/mount_apfs -o noatime,nosuid,owners "$dev" "$mountpoint"
MOUNT

sudo -A /bin/chmod 0755 /usr/local/libexec/mac-builder-mount-nix

cat <<'PLIST' | sudo -A /usr/bin/tee /Library/LaunchDaemons/org.nixos.darwin-store.plist >/dev/null
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>org.nixos.darwin-store</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/libexec/mac-builder-mount-nix</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
</dict>
</plist>
PLIST

sudo -A /bin/chmod 0644 /Library/LaunchDaemons/org.nixos.darwin-store.plist

sudo -A /bin/launchctl bootout system/org.nixos.darwin-store >/dev/null 2>&1 || true
sudo -A /bin/launchctl bootstrap system /Library/LaunchDaemons/org.nixos.darwin-store.plist
sudo -A /bin/launchctl kickstart -k system/org.nixos.darwin-store

i=0
while [ "$(/usr/sbin/diskutil info -plist /nix 2>/dev/null | /usr/bin/plutil -extract VolumeUUID raw - 2>/dev/null || true)" != "$(/usr/sbin/diskutil info -plist "Nix Store" | /usr/bin/plutil -extract VolumeUUID raw -)" ]; do
  i=$((i + 1))
  [ "$i" -ge 60 ] && { echo "mac-builder-deploy: failed to mount /nix" >&2; exit 1; }
  sleep 1
done
"#;

const ETC_BACKUP_SCRIPT: &str = r#"set -eu

if ! id -u nix-builder >/dev/null 2>&1; then
  sudo -A /usr/sbin/sysadminctl -addUser nix-builder -UID 502 -GID 20 -home /Users/nix-builder -shell /bin/zsh >/dev/null 2>&1 || true
  if ! id -u nix-builder >/dev/null 2>&1; then
    echo "mac-builder-deploy: failed to create the nix-builder user" >&2
    exit 1
  fi
fi

if [ ! -d /Users/nix-builder ]; then
  sudo -A /usr/sbin/createhomedir -c -u nix-builder >/dev/null 2>&1 || true
fi

sudo -A /usr/bin/dscl . -create /Users/nix-builder IsHidden 1
sudo -A /usr/bin/dscl . -create /Users/nix-builder PrimaryGroupID 20
sudo -A /usr/bin/dscl . -create /Users/nix-builder UserShell /bin/zsh
sudo -A /usr/sbin/dseditgroup -o edit -a nix-builder -t user com.apple.access_ssh >/dev/null

if [ ! -e /run/current-system ]; then
  for f in /etc/bashrc /etc/zshrc; do
    if [ -f "$f" ] && [ ! -L "$f" ] && grep -q 'nix-daemon.sh' "$f" 2>/dev/null; then
      sudo -A /bin/mv -f "$f" "$f.before-nix-darwin"
    fi
  done
fi
"#;

struct Options {
    repo: PathBuf,
    op: String,
}

fn required_value(args: &[String], index: usize, option: &str) -> Result<String, i32> {
    match args
        .get(index + 1)
        .filter(|value| !value.is_empty() && !value.starts_with("--"))
    {
        Some(value) => Ok(value.clone()),
        None => {
            eprintln!("mac-builder-deploy: {option} requires a path");
            Err(2)
        }
    }
}

fn parse_args(args: &[String]) -> Result<Options, i32> {
    let cwd = env::current_dir().map_err(|error| {
        eprintln!("mac-builder-deploy: cannot determine current directory: {error}");
        1
    })?;
    let mut repo = None;
    let mut op = env::var("OP_BIN")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "op".to_owned());
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--op-bin" => {
                op = required_value(args, index, "--op-bin")?;
                index += 2;
            }
            "--" => {
                if index + 1 < args.len() {
                    if repo.is_some() || index + 2 != args.len() {
                        eprintln!("mac-builder-deploy: unexpected arguments");
                        return Err(2);
                    }
                    repo = Some(PathBuf::from(&args[index + 1]));
                }
                break;
            }
            argument => {
                if repo.is_some() {
                    eprintln!("mac-builder-deploy: unexpected argument: {argument}");
                    return Err(2);
                }
                repo = Some(PathBuf::from(argument));
                index += 1;
            }
        }
    }
    Ok(Options {
        repo: repo.unwrap_or(cwd),
        op,
    })
}

fn print_stderr(bytes: &[u8]) {
    if !bytes.is_empty() {
        let _ = io::stderr().write_all(bytes);
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

fn pinned_nix_darwin_revision(repo: &Path) -> Result<String, ()> {
    let lock = repo.join("flake.lock");
    let output = Command::new("jq")
        .args(["-er", NIX_DARWIN_FILTER])
        .arg(&lock)
        .output()
        .map_err(|error| {
            eprintln!("mac-builder-deploy: cannot read pinned nix-darwin input: {error}");
        })?;
    print_stderr(&output.stderr);
    if !output.status.success() {
        return Err(());
    }
    let revision = String::from_utf8_lossy(&output.stdout)
        .trim_end_matches('\n')
        .to_owned();
    if revision.len() != 40 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(());
    }
    Ok(revision)
}

fn read_secret(op: &str, reference: &str) -> Result<Vec<u8>, i32> {
    let output = Command::new(op)
        .args(["read", reference])
        .output()
        .map_err(|error| {
            eprintln!("mac-builder-deploy: cannot run 1Password CLI: {error}");
            1
        })?;
    print_stderr(&output.stderr);
    if !output.status.success() {
        return Err(exit_code(output.status));
    }
    let mut secret = output.stdout;
    while secret.last() == Some(&b'\n') {
        secret.pop();
    }
    Ok(secret)
}

fn remote_command(ssh_config: &Path, command: &str) -> Command {
    let mut ssh = Command::new("ssh");
    ssh.arg("-F")
        .arg(ssh_config)
        .arg(REMOTE_HOST)
        .arg(command)
        .stdin(Stdio::null());
    ssh
}

fn remote_status(ssh_config: &Path, command: &str) -> Result<ExitStatus, i32> {
    remote_command(ssh_config, command)
        .status()
        .map_err(|error| {
            eprintln!("mac-builder-deploy: cannot run ssh: {error}");
            1
        })
}

fn remote_with_bytes(ssh_config: &Path, command: &str, input: &[u8]) -> Result<ExitStatus, i32> {
    let mut child = remote_command(ssh_config, command)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| {
            eprintln!("mac-builder-deploy: cannot run ssh: {error}");
            1
        })?;
    let write_result = child.stdin.take().unwrap().write_all(input);
    let status = child.wait().map_err(|error| {
        eprintln!("mac-builder-deploy: cannot wait for ssh: {error}");
        1
    })?;
    if let Err(error) = write_result {
        eprintln!("mac-builder-deploy: cannot send remote input: {error}");
        return Err(1);
    }
    Ok(status)
}

fn check_remote(status: ExitStatus) -> Result<(), i32> {
    if status.success() {
        Ok(())
    } else {
        Err(exit_code(status))
    }
}

fn stream_repo(repo: &Path, ssh_config: &Path) -> Result<(), i32> {
    let mut tar = Command::new("tar")
        .args([
            "--exclude=.git",
            "--exclude=.direnv",
            "--exclude=result",
            "--exclude=result-*",
            "--exclude=.pre-commit-config.yaml",
            "-cf",
            "-",
            "-C",
        ])
        .arg(repo)
        .arg(".")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| {
            eprintln!("mac-builder-deploy: cannot run tar: {error}");
            1
        })?;
    let tar_output = tar.stdout.take().unwrap();
    let mut gzip = match Command::new("gzip")
        .stdin(Stdio::from(tar_output))
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            let _ = tar.wait();
            eprintln!("mac-builder-deploy: cannot run gzip: {error}");
            return Err(1);
        }
    };
    let gzip_output = gzip.stdout.take().unwrap();
    let ssh_status = match remote_command(ssh_config, &format!("tar -xzf - -C '{SCRATCH}'"))
        .stdin(Stdio::from(gzip_output))
        .status()
    {
        Ok(status) => status,
        Err(error) => {
            let _ = gzip.wait();
            let _ = tar.wait();
            eprintln!("mac-builder-deploy: cannot run ssh: {error}");
            return Err(1);
        }
    };
    let gzip_status = gzip.wait().map_err(|error| {
        eprintln!("mac-builder-deploy: cannot wait for gzip: {error}");
        1
    })?;
    let tar_status = tar.wait().map_err(|error| {
        eprintln!("mac-builder-deploy: cannot wait for tar: {error}");
        1
    })?;
    for status in [ssh_status, gzip_status, tar_status] {
        check_remote(status)?;
    }
    Ok(())
}

fn run(options: Options) -> i32 {
    if !options.repo.join("flake.nix").is_file() || !options.repo.join("flake.lock").is_file() {
        eprintln!(
            "mac-builder-deploy: {} is not a locked flake (usage: mac-builder-deploy [REPO])",
            options.repo.display()
        );
        return 1;
    }
    let nix_darwin_revision = match pinned_nix_darwin_revision(&options.repo) {
        Ok(revision) => revision,
        Err(()) => {
            eprintln!(
                "mac-builder-deploy: {} is not a locked flake with a pinned nix-darwin input",
                options.repo.display()
            );
            return 1;
        }
    };
    let lima_home = match env::var("LIMA_HOME") {
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => match env::var("HOME") {
            Ok(home) => PathBuf::from(home).join(".local/state/lima"),
            Err(error) => {
                eprintln!("mac-builder-deploy: HOME is not set: {error}");
                return 1;
            }
        },
    };
    let ssh_config = lima_home.join("mac-builder").join("ssh.config");

    let probe = Command::new("ssh")
        .arg("-F")
        .arg(&ssh_config)
        .arg(REMOTE_HOST)
        .arg("true")
        .stdin(Stdio::null())
        .status();
    if !probe.is_ok_and(|status| status.success()) {
        eprintln!(
            "mac-builder-deploy: connection error: unable to reach {REMOTE_HOST} via {}",
            ssh_config.display()
        );
        return 1;
    }

    let vm_password_ref = env::var("MAC_BUILDER_VM_PASSWORD_REF")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_VM_PASSWORD_REF.to_owned());
    let vm_password = match read_secret(&options.op, &vm_password_ref) {
        Ok(secret) => secret,
        Err(status) => return status,
    };
    let askpass_setup = "umask 077 && cat > /tmp/mac-builder-password && printf '%s\\n' '#!/bin/sh' 'cat /tmp/mac-builder-password' > /tmp/mac-builder-askpass && chmod 700 /tmp/mac-builder-askpass";
    match remote_with_bytes(&ssh_config, askpass_setup, &vm_password) {
        Ok(status) => {
            if let Err(status) = check_remote(status) {
                return status;
            }
        }
        Err(status) => return status,
    }

    let scratch_setup = format!("rm -rf '{SCRATCH}' && mkdir -p '{SCRATCH}'");
    match remote_status(&ssh_config, &scratch_setup).and_then(check_remote) {
        Ok(()) => {}
        Err(status) => return status,
    }
    if let Err(status) = stream_repo(&options.repo, &ssh_config) {
        return status;
    }

    let age_key_ref = env::var("MAC_BUILDER_AGE_KEY_REF")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_AGE_KEY_REF.to_owned());
    let age_key = match read_secret(&options.op, &age_key_ref) {
        Ok(secret) => secret,
        Err(status) => return status,
    };
    for (command, input) in [
        (
            "SUDO_ASKPASS=/tmp/mac-builder-askpass sudo -A /usr/bin/install -d -m 0755 -o root -g wheel /var/lib/sops-nix",
            None,
        ),
        (
            r#"SUDO_ASKPASS=/tmp/mac-builder-askpass sudo -A /bin/sh -c 'umask 077 && tmp=$(/usr/bin/mktemp /var/lib/sops-nix/key.txt.XXXXXX) && trap "/bin/rm -f $tmp" 0 && /bin/cat > "$tmp" && /bin/mv -f "$tmp" /var/lib/sops-nix/key.txt'"#,
            Some(age_key.as_slice()),
        ),
    ] {
        let result = match input {
            Some(input) => remote_with_bytes(&ssh_config, command, input),
            None => remote_status(&ssh_config, command),
        };
        match result.and_then(check_remote) {
            Ok(()) => {}
            Err(status) => return status,
        }
    }

    let volume_command = "SUDO_ASKPASS=/tmp/mac-builder-askpass sh -s";
    match remote_with_bytes(&ssh_config, volume_command, NIX_VOLUME_SCRIPT.as_bytes())
        .and_then(check_remote)
    {
        Ok(()) => {}
        Err(status) => return status,
    }

    let install_nix = "if [ ! -x /nix/var/nix/profiles/default/bin/nix ]; then curl -fsSL https://nixos.org/nix/install | SUDO_ASKPASS=/tmp/mac-builder-askpass sudo -A env NIX_VOLUME_CREATE=0 sh; fi";
    match remote_status(&ssh_config, install_nix).and_then(check_remote) {
        Ok(()) => {}
        Err(status) => return status,
    }

    let etc_backup_command = "SUDO_ASKPASS=/tmp/mac-builder-askpass sh -s";
    match remote_with_bytes(
        &ssh_config,
        etc_backup_command,
        ETC_BACKUP_SCRIPT.as_bytes(),
    )
    .and_then(check_remote)
    {
        Ok(()) => {}
        Err(status) => return status,
    }

    let current_rebuild = "SUDO_ASKPASS=/tmp/mac-builder-askpass sudo -A -H env NIX_CONFIG='experimental-features = nix-command flakes' /run/current-system/sw/bin/darwin-rebuild switch --flake '/tmp/mac-builder-deploy#mac-builder'";
    if remote_status(
        &ssh_config,
        "test -x /run/current-system/sw/bin/darwin-rebuild",
    )
    .is_ok_and(|status| status.success())
    {
        match remote_status(&ssh_config, current_rebuild).and_then(check_remote) {
            Ok(()) => {}
            Err(status) => return status,
        }
    } else {
        let installed_rebuild = "SUDO_ASKPASS=/tmp/mac-builder-askpass sudo -A -H env NIX_CONFIG='experimental-features = nix-command flakes' /nix/var/nix/profiles/default/bin/darwin-rebuild switch --flake '/tmp/mac-builder-deploy#mac-builder'";
        if remote_status(
            &ssh_config,
            "test -x /nix/var/nix/profiles/default/bin/darwin-rebuild",
        )
        .is_ok_and(|status| status.success())
        {
            match remote_status(&ssh_config, installed_rebuild).and_then(check_remote) {
                Ok(()) => {}
                Err(status) => return status,
            }
        } else {
            let fallback = format!(
                "SUDO_ASKPASS=/tmp/mac-builder-askpass sudo -A -H env NIX_CONFIG='experimental-features = nix-command flakes' /nix/var/nix/profiles/default/bin/nix run github:LnL7/nix-darwin/{nix_darwin_revision} -- switch --flake '{SCRATCH}#mac-builder'"
            );
            match remote_status(&ssh_config, &fallback).and_then(check_remote) {
                Ok(()) => {}
                Err(status) => return status,
            }
        }
    }

    println!("mac-builder-deploy: switched guest to mac-builder; scratch tree left at {SCRATCH}.");
    0
}

fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(status) => process::exit(status),
    };
    process::exit(run(options));
}
