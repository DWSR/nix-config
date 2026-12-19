# Technology Stack

## Architecture

The root Nix flake composes independently evaluable area flakes. The standalone
interface lets an area be checked against fixtures; root checks cover the real
host configurations and the interfaces between areas.

## Core Technologies

- Nix flakes and nixpkgs define configuration, package builds, and checks. Use
  the locked release package set as the baseline and select from the separate
  unstable set explicitly when needed.
- nix-darwin and Home Manager manage macOS system and user settings. NixOS
  manages Linux builders and guests.
- Node runs repository-owned JavaScript and TypeScript tooling and tests.
  Rust binaries (`nix-config`, `nixtest-companion`) power CI planning, repository
  validation, and Nixtest evaluator companions.

## Key Libraries

Use the nixpkgs module system and `lib` to expose reusable configuration options.
Use SOPS/age with `sops-nix` for encrypted secret material. Bind secrets at runtime
through credential files or OS facilities; keep plaintext out of derivations,
logs, and test fixtures.

## Development Standards

### Type Safety

Declare module interfaces with `lib.mkOption` types and descriptions. Use
`lib.mkEnableOption` and `lib.mkIf` for opt-in features, and assertions with
actionable messages for relationships between options.

### Code Quality

Use `nixfmt`, `statix`, and `deadnix` through the pinned tooling. The
[repository checks](../../checks/repo.nix) define the canonical `prek` hooks,
including dependency age and secret scanning. Derive home and temporary paths
from the runtime or module configuration. Prefer locked inputs or hash-checked
nixpkgs fetchers for package sources.

### Testing

Use area fixtures for module and package contracts, and root integration checks
for real host and cross-area wiring. Keep executable and service behavior in a
runtime check that exercises the artifact. Use neutral values for credentials
and host identity in fixtures.

Follow the test-only Nixtest pilot in Home Base when migrating Nix contracts.
Keep legacy coverage until the corresponding check proves parity in CI.

Native Nix CI runs on `aarch64-darwin` and `aarch64-linux`. Intel Darwin is
evaluate-only where supported. Publishing a `checks.<system>` output does not
schedule it: route new root selectors through the reviewed CI inventory and
test planner changes. Consult the [flake layout guide](../../docs/flake-layout.md)
for platform and routing rules.

## Development Environment

### Required Tools

Use Nix with flake support. The root development shell pins repo tooling; direnv
can enter it via `use flake`. Run `prek` from that shell for hook checks.

### Common Commands

Run from the repository root:

```bash
# Enter the development shell.
nix develop

# Evaluate the affected area, or root when composition changes.
nix flake check --no-build 'path:.?dir=flakes/home-base'
nix flake check --no-build 'path:.'

# Execute one area check on a supported target.
nix build --no-link \
  'path:.?dir=flakes/home-base#checks.aarch64-darwin.shell-render'

# Validate CI routing changes.
nix build --no-link '.#checks.aarch64-darwin.flake-layout-scope'
```

Selector discovery and `--no-build` evaluation do not prove a check ran. Build
the selected check derivation to exercise it.

## Key Technical Decisions

- Keep the root and affected area locks in sync when updating shared inputs so
  standalone and composed checks use the same resolved sources. Preserve
  intentional, documented pin differences.
- Validate on the platform where the behavior belongs. Keep platform-neutral
  fixtures portable and use native checks for OS-specific integrations.
