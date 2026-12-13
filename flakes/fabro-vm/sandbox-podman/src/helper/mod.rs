//! Guest-side runtime: the fixed keeper entry point and the exec and
//! workspace handlers it dispatches to.

pub mod exec;
/// Bounded file reads and staged atomic writes, in their own module so the
/// lookup seam stays readable.
#[cfg(target_os = "linux")]
pub mod file;
pub mod keeper;
/// Directory and metadata mutations on the workspace handle, in their own
/// module so the lookup seam stays readable.
#[cfg(target_os = "linux")]
mod mutate;
/// The one atomic temp-entry publish every workspace rewrite uses.
#[cfg(target_os = "linux")]
mod publish;
/// Bounded search and replacement over the workspace walker, in their own
/// module so the lookup seam stays readable.
#[cfg(target_os = "linux")]
mod search;
#[cfg(target_os = "linux")]
pub mod workspace;

/// Non-Linux stand-in: the helper ships only for `aarch64-linux` and the
/// descriptor-rooted lookups need Linux `openat2`, so every file request is
/// unsupported where the real module cannot exist. The keeper's dispatch is the
/// same on every host that builds the crate.
#[cfg(not(target_os = "linux"))]
pub mod workspace {
    use crate::helper_wire::{FileRequest, Response, WireError};

    pub struct Workspace;

    pub fn dispatch(_workspace: &mut Option<Workspace>, _request: &FileRequest) -> Response {
        Response::Error(WireError::Unsupported)
    }
}

/// As above, for the byte transfer: the byte paths are the same Linux-only
/// implementation, so the stand-in answers `Unsupported` without touching the
/// request stream.
#[cfg(not(target_os = "linux"))]
pub mod file {
    use crate::helper::workspace::Workspace;
    use crate::helper_wire::{FileRequest, Response, WireError};
    use std::io::{self, Read, Write};

    pub fn dispatch(
        _workspace: &mut Option<Workspace>,
        _request: &FileRequest,
        _input: &mut impl Read,
        _output: &mut impl Write,
    ) -> io::Result<Option<Response>> {
        Ok(Some(Response::Error(WireError::Unsupported)))
    }
}
