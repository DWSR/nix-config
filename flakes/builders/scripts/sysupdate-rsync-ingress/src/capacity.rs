use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

pub fn expanded_bytes(path: &Path) -> Result<u64, String> {
    let mut child = Command::new("zstd")
        .args(["--quiet", "--decompress", "--stdout", "--"])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot start zstd for {}: {error}", path.display()))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "zstd stdout pipe was not created".to_owned())?;
    let mut expanded = 0u64;
    let mut buffer = [0; 64 * 1024];
    loop {
        let read = stdout
            .read(&mut buffer)
            .map_err(|error| format!("cannot decompress {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        expanded = expanded
            .checked_add(read as u64)
            .ok_or_else(|| format!("expanded size overflows for {}", path.display()))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("cannot wait for zstd: {error}"))?;
    if !status.success() {
        return Err(format!("zstd rejected {}", path.display()));
    }
    Ok(expanded)
}

pub fn round_up(bytes: u64, block_size: u64) -> Result<u64, String> {
    if block_size == 0 {
        return Err("filesystem block size is zero".to_owned());
    }
    let blocks = bytes
        .checked_add(block_size - 1)
        .ok_or_else(|| "rounded artifact size overflows".to_owned())?
        / block_size;
    blocks
        .checked_mul(block_size)
        .ok_or_else(|| "rounded artifact size overflows".to_owned())
}

pub fn peak_admission_bytes(
    artifact_sizes: &[u64],
    block_size: u64,
    metadata_reserve: u64,
    headroom: u64,
) -> Result<u64, String> {
    let rounded = artifact_sizes.iter().try_fold(0u64, |sum, size| {
        sum.checked_add(round_up(*size, block_size)?)
            .ok_or_else(|| "rounded artifact total overflows".to_owned())
    })?;
    rounded
        .checked_mul(2)
        .and_then(|copies| copies.checked_add(metadata_reserve))
        .and_then(|required| required.checked_add(headroom))
        .ok_or_else(|| "staging peak requirement overflows".to_owned())
}

pub fn regular_file_bytes(path: &Path) -> Result<u64, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
    if metadata.file_type().is_file() {
        return Ok(metadata.len());
    }
    if !metadata.file_type().is_dir() {
        return Ok(0);
    }
    fs::read_dir(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?
        .try_fold(0u64, |sum, entry| {
            let entry =
                entry.map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            sum.checked_add(regular_file_bytes(&entry.path())?)
                .ok_or_else(|| format!("file total overflows under {}", path.display()))
        })
}

#[cfg(test)]
mod tests {
    use super::{expanded_bytes, peak_admission_bytes, round_up};

    #[test]
    fn rounds_artifacts_and_calculates_peak_with_checked_arithmetic() {
        assert_eq!(round_up(4097, 4096).unwrap(), 8192);
        assert_eq!(
            peak_admission_bytes(&[4097, 1, 8192], 4096, 100, 200).unwrap(),
            41_260
        );
        assert!(round_up(u64::MAX, 4096).is_err());
        assert!(peak_admission_bytes(&[u64::MAX], 4096, 0, 0).is_err());
    }

    #[test]
    fn streams_expanded_zstd_artifact_size() {
        use std::fs;
        use std::process::Command;

        let temp = std::env::temp_dir().join(format!(
            "sysupdate-rsync-capacity-{}.zst",
            std::process::id()
        ));
        let source = temp.with_extension("source");
        let bytes = vec![b'x'; 1024 * 1024];
        fs::write(&source, &bytes).unwrap();
        let status = Command::new("zstd")
            .args(["--quiet", "--force", "-o"])
            .arg(&temp)
            .arg(&source)
            .status()
            .expect("run zstd");
        assert!(status.success());
        assert_eq!(expanded_bytes(&temp).unwrap(), bytes.len() as u64);
        let _ = fs::remove_file(temp);
        let _ = fs::remove_file(source);
    }
}
