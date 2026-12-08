//! Shared exports for the `sandbox-podman` worker and its fixed in-container
//! `sandbox-helper` guest binary.
//!
//! The two targets are built from one locked Cargo workspace so the helper
//! frame types can be shared with the driver without importing the worker's
//! runtime dependencies.

pub mod helper_wire;
pub mod wire;

/// Name of the iii worker this package registers.
pub const WORKER_NAME: &str = "sandbox-podman";

/// Name of the fixed in-container helper binary.
pub const HELPER_NAME: &str = "sandbox-helper";

/// Stable identity line printed by both binaries for `--version`.
pub fn version_line(binary: &str) -> String {
    format!("{binary} {}", env!("CARGO_PKG_VERSION"))
}
