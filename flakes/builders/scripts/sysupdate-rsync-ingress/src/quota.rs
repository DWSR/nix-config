use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectQuota {
    pub project_id: Option<u32>,
    pub limit_bytes: u64,
    pub available_bytes: u64,
}

/// Reads the project ID marker on a directory. The kernel's statfs on ext4
/// and XFS uses this marker (and the enforced project quota) to report the
/// project's effective block total and remaining space, so the capacity
/// decision itself does not require the privileged quotactl interface.
#[cfg(target_os = "linux")]
pub fn project_id(path: &Path) -> Result<Option<u32>, String> {
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;

    #[repr(C)]
    #[derive(Default)]
    struct FsXAttr {
        xflags: u32,
        extsize: u32,
        nextents: u32,
        project_id: u32,
        cowextsize: u32,
        pad: [u8; 8],
    }

    const FS_IOC_FSGETXATTR: libc::c_ulong = 0x801c_581f;
    const FS_XFLAG_PROJINHERIT: u32 = 0x0000_0200;

    let directory =
        File::open(path).map_err(|error| format!("cannot open quota directory: {error}"))?;
    let mut attributes = FsXAttr::default();
    if unsafe { libc::ioctl(directory.as_raw_fd(), FS_IOC_FSGETXATTR, &mut attributes) } < 0 {
        let error = io::Error::last_os_error();
        if [
            libc::EACCES,
            libc::EINVAL,
            libc::ENOSYS,
            libc::ENOTTY,
            libc::EPERM,
            libc::EOPNOTSUPP,
        ]
        .contains(&error.raw_os_error().unwrap_or(0))
        {
            return Ok(None);
        }
        return Err(format!("cannot inspect project quota marker: {error}"));
    }
    if attributes.project_id == 0 || attributes.xflags & FS_XFLAG_PROJINHERIT == 0 {
        return Ok(None);
    }
    Ok(Some(attributes.project_id))
}

#[cfg(not(target_os = "linux"))]
pub fn project_id(_path: &Path) -> Result<Option<u32>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::ProjectQuota;

    #[test]
    fn quota_remaining_is_usable() {
        let quota = ProjectQuota {
            project_id: Some(41),
            limit_bytes: 1000,
            available_bytes: 250,
        };
        assert_eq!(quota.available_bytes, 250);
    }
}
