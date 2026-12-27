use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::{PermissionsExt, chown, symlink};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn tmp_path(path: &Path) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("remove {}: {err}", path.display())),
    }
}

fn atomic_symlink(source: &Path, target: &Path) -> Result<(), String> {
    let tmp = tmp_path(target);
    remove_if_exists(&tmp)?;
    symlink(source, &tmp).map_err(|err| {
        format!(
            "symlink {} -> {}: {err}",
            tmp.display(),
            source.display()
        )
    })?;
    fs::rename(&tmp, target)
        .map_err(|err| format!("rename {} to {}: {err}", tmp.display(), target.display()))
}

fn is_static_dir(static_path: &Path, dir: &Path) -> Result<bool, String> {
    let entries = fs::read_dir(dir).map_err(|err| format!("read {}: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("read {}: {err}", dir.display()))?;
        let path = entry.path();
        let metadata =
            fs::symlink_metadata(&path).map_err(|err| format!("stat {}: {err}", path.display()))?;
        if metadata.file_type().is_symlink() {
            let target = fs::read_link(&path)
                .map_err(|err| format!("readlink {}: {err}", path.display()))?;
            if !(target == static_path || target.starts_with(static_path)) {
                return Ok(false);
            }
        } else if metadata.file_type().is_dir() {
            if !is_static_dir(static_path, &path)? {
                return Ok(false);
            }
        } else {
            return Ok(false);
        }
    }
    Ok(true)
}

fn cleanup_obsolete(
    root: &Path,
    static_path: &Path,
    dir: &Path,
    top_level: bool,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|err| format!("read {}: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("read {}: {err}", dir.display()))?;
        let path = entry.path();
        if top_level && entry.file_name() == OsStr::new("nixos") {
            continue;
        }
        let metadata =
            fs::symlink_metadata(&path).map_err(|err| format!("stat {}: {err}", path.display()))?;
        if metadata.file_type().is_symlink() {
            let target = fs::read_link(&path)
                .map_err(|err| format!("readlink {}: {err}", path.display()))?;
            if target == static_path || target.starts_with(static_path) {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|err| format!("strip {}: {err}", path.display()))?;
                let static_target = static_path.join(rel);
                let still_symlink = fs::symlink_metadata(&static_target)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false);
                if !still_symlink {
                    eprintln!("removing obsolete symlink '{}'...", path.display());
                    remove_if_exists(&path)?;
                }
            }
        } else if metadata.file_type().is_dir() {
            cleanup_obsolete(root, static_path, &path, false)?;
        }
    }
    Ok(())
}

fn collect_static_entries(dir: &Path, entries: &mut Vec<PathBuf>) -> Result<(), String> {
    let read = fs::read_dir(dir).map_err(|err| format!("read {}: {err}", dir.display()))?;
    for entry in read {
        let entry = entry.map_err(|err| format!("read {}: {err}", dir.display()))?;
        let path = entry.path();
        let metadata =
            fs::symlink_metadata(&path).map_err(|err| format!("stat {}: {err}", path.display()))?;
        if metadata.file_type().is_dir() {
            collect_static_entries(&path, entries)?;
        } else {
            entries.push(path);
        }
    }
    Ok(())
}

fn resolve_id(root: &Path, kind: &str, value: &str) -> Result<u32, String> {
    if let Some(numeric) = value.strip_prefix('+') {
        return numeric
            .parse()
            .map_err(|err| format!("invalid {kind} id {value:?}: {err}"));
    }
    let content = fs::read_to_string(root.join(kind))
        .map_err(|err| format!("read {}: {err}", root.join(kind).display()))?;
    for line in content.lines() {
        let mut fields = line.split(':');
        if fields.next() == Some(value) {
            return fields
                .nth(1)
                .ok_or_else(|| format!("{kind} entry {value:?} has no id"))?
                .parse()
                .map_err(|err| format!("invalid {kind} id for {value:?}: {err}"));
        }
    }
    Err(format!("{kind} entry {value:?} not found"))
}

fn setup(root: &Path, etc: &Path) -> Result<(), String> {
    if !etc.is_dir() {
        return Err(format!("missing etc tree at {}", etc.display()));
    }

    let static_path = root.join("static");
    atomic_symlink(etc, &static_path)?;
    cleanup_obsolete(root, &static_path, root, true)?;

    let mut old_copied = Vec::new();
    let clean_path = root.join(".clean");
    if let Ok(content) = fs::read_to_string(&clean_path) {
        old_copied.extend(
            content
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_owned),
        );
    }

    let mut entries = Vec::new();
    collect_static_entries(&static_path, &mut entries)?;

    let mut created = HashSet::new();
    let mut new_copied = Vec::new();

    for src in entries {
        let rel_path = src
            .strip_prefix(&static_path)
            .map_err(|err| format!("strip {}: {err}", src.display()))?
            .to_path_buf();
        let rel = rel_path
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 etc path: {}", rel_path.display()))?
            .to_owned();

        let file_name = src
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| format!("non-UTF-8 etc name: {}", src.display()))?;
        let is_sidecar = [".mode", ".uid", ".gid"].iter().any(|suffix| {
            file_name
                .strip_suffix(suffix)
                .is_some_and(|base| fs::symlink_metadata(src.with_file_name(base)).is_ok())
        });
        if is_sidecar {
            continue;
        }

        let metadata =
            fs::symlink_metadata(&src).map_err(|err| format!("stat {}: {err}", src.display()))?;
        let target = root.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("mkdir {}: {err}", parent.display()))?;
        }
        created.insert(rel.clone());

        let mode_path = with_suffix(&src, ".mode");
        if mode_path.exists() {
            let mode = fs::read_to_string(&mode_path)
                .map_err(|err| format!("read {}: {err}", mode_path.display()))?
                .trim()
                .to_owned();
            if mode == "direct-symlink" {
                let link_target = fs::read_link(&src)
                    .map_err(|err| format!("readlink {}: {err}", src.display()))?;
                atomic_symlink(&link_target, &target)?;
            } else {
                let uid_path = with_suffix(&src, ".uid");
                let gid_path = with_suffix(&src, ".gid");
                let uid_value = fs::read_to_string(&uid_path)
                    .map_err(|err| format!("read {}: {err}", uid_path.display()))?;
                let gid_value = fs::read_to_string(&gid_path)
                    .map_err(|err| format!("read {}: {err}", gid_path.display()))?;
                let uid = resolve_id(root, "passwd", uid_value.trim())?;
                let gid = resolve_id(root, "group", gid_value.trim())?;
                let mode = u32::from_str_radix(&mode, 8)
                    .map_err(|err| format!("invalid mode {mode:?}: {err}"))?;
                let tmp = tmp_path(&target);
                remove_if_exists(&tmp)?;
                fs::copy(&src, &tmp)
                    .map_err(|err| format!("copy {} to {}: {err}", src.display(), tmp.display()))?;
                chown(&tmp, Some(uid), Some(gid))
                    .map_err(|err| format!("chown {}: {err}", tmp.display()))?;
                fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
                    .map_err(|err| format!("chmod {}: {err}", tmp.display()))?;
                fs::rename(&tmp, &target)
                    .map_err(|err| format!("rename {} to {}: {err}", tmp.display(), target.display()))?;
                new_copied.push(rel);
            }
        } else if metadata.file_type().is_symlink() {
            if let Ok(target_meta) = fs::symlink_metadata(&target) {
                if !target_meta.file_type().is_symlink() && target_meta.file_type().is_dir() {
                    if is_static_dir(&static_path, &target)? {
                        fs::remove_dir_all(&target)
                            .map_err(|err| format!("remove {}: {err}", target.display()))?;
                    } else {
                        eprintln!(
                            "warning: {} contains user files; skipping symlink",
                            target.display()
                        );
                        continue;
                    }
                }
            }
            atomic_symlink(&static_path.join(&rel_path), &target)?;
        }
    }

    for rel in old_copied {
        if !created.contains(&rel) {
            let path = root.join(&rel);
            eprintln!("removing obsolete file '{}'...", path.display());
            remove_if_exists(&path)?;
        }
    }

    new_copied.sort();
    let mut clean = String::new();
    for rel in new_copied {
        clean.push_str(&rel);
        clean.push('\n');
    }
    let clean_tmp = root.join(".clean.tmp");
    fs::write(&clean_tmp, clean)
        .map_err(|err| format!("write {}: {err}", clean_tmp.display()))?;
    fs::rename(&clean_tmp, &clean_path)
        .map_err(|err| format!("rename {} to {}: {err}", clean_tmp.display(), clean_path.display()))?;

    OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("NIXOS"))
        .map_err(|err| format!("touch {}: {err}", root.join("NIXOS").display()))?;

    Ok(())
}

fn main() -> ExitCode {
    let etc = match env::args_os().nth(1) {
        Some(arg) => PathBuf::from(arg),
        None => {
            eprintln!("setup-etc: missing etc tree");
            return ExitCode::FAILURE;
        }
    };
    match setup(Path::new("/etc"), &etc) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("setup-etc: {err}");
            ExitCode::FAILURE
        }
    }
}
