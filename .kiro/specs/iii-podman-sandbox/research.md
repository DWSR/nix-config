# Research: iii-podman-sandbox

## Synthesis

- iii's stock router can bind a separately registered adapter without an engine patch. The pinned engine defines ephemeral contract 1.2. Its contract crate is unpublished and Elastic-2.0; the separately published Rust `iii-sdk` 0.26.0 is Apache-2.0. Use the upstream schemas as a conformance reference, not the upstream implementation as vendored code.
- Rootless Podman can run without an API listener. A separate UID alone does not exclude host `containers.conf` drop-ins or subscription mounts. The existing Fabro context is unsuitable for this workload.
- Source review establishes compatibility and available controls, not their effectiveness on a running Linux host. The disposable fixture must demonstrate them before implementation is accepted.

## Gap Analysis

| Requirement | Existing asset | Gap |
| --- | --- | --- |
| 1 | [`iii` 0.26.0 package](../../../flakes/fabro-vm/overlays/iii.nix) and built-in router | Missing: Podman registration, handlers, wire tests, and a private binding in the fixture. The separate AgentMemory engine is not the target. |
| 2–4 | Pinned upstream ephemeral schemas and SDK byte channels | Missing: approved image lookup, session/execution state, and container-local file operations. Existing Fabro image helpers are not API handlers. |
| 5–6 | [Guest Podman configuration](../../../configurations/fabro-vm/default.nix) and [Fabro mounts](../../../flakes/fabro-vm/sandbox.nix) | Constraint: rootful socket and global store/daemon/`/tmp` mounts. Missing: self-contained image, private rootless context, control preflight, and owned-container recovery. |
| 7 | [Fabro area flake](../../../flakes/fabro-vm/flake.nix) and [standalone checks](../../../flakes/fabro-vm/checks/default.nix) | Missing: package, private setup guide, and real integration fixture. The [existing loader fixture](../../../flakes/fabro-vm/checks/sandbox-loader-fixture.nix) substitutes Podman. |

| Approach | Fit | Trade-off |
| --- | --- | --- |
| Extend Fabro's Docker-compatible provider | Does not meet the trust boundary | Its rootful control socket, host mounts, and shared image lifetime are coupled to Fabro. Replacing them would change another execution path. |
| New worker, private rootless CLI | Fits the existing iii router without another service | Requires bounded subprocess I/O and explicit exit-status, deadline, and reclamation handling. |
| New worker, private rootless Unix API | Same workload isolation with service-managed execution sessions | Adds endpoint lifecycle, socket authority, and attach framing. It does not eliminate the need to verify descendant reclamation. |

**Effort: L; risk: high.** File API parity and byte streams are substantial. Main risks are inherited mounts, unverified resource enforcement, and indefinite orphans, not router registration.

## Evidence

### iii engine and SDK

- The `iii/v0.26.0` tag resolves to [`93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5`](https://github.com/iii-hq/iii/commit/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5). The [router docs](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/engine/src/workers/sandbox/README.md#L96-L120) describe standalone `sandbox.adapter` and `sandbox.namespace`; the [cross-namespace test](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/engine/tests/sandbox_router_e2e.rs#L323-L350) uses an independently registered adapter. The engine [checks the major version and forwards data, metadata, and results](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/engine/src/workers/sandbox/router.rs#L76-L200).
- The [operation registry](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/src/operations.rs#L75-L197) has 16 ephemeral operations; the [version handshake](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/src/info.rs#L9-L72) is separate. The [operation schemas](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/tests/fixtures/operation_schemas.json) and [wire types](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/src/ephemeral.rs) capture compatibility details that examples omit.
- The [engine protocol](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/docs/reference/engine-protocol.mdx#L47-L83) puts channel upgrades on the worker listener, not a separate `iii-stream` listener. The [SDK](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/sdk/packages/rust/iii/src/channels.rs#L121-L352) exposes binary frame operations. Use bounded frame reads; the convenience `read_all` collects the entire stream.
- The [error contract](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/src/errors.rs#L84-L140) puts typed JSON in `invocation_failed.message`. The SDK can prepend `handler error: `. [Code meanings](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/docs/creating-workers/sandboxes.mdx#L836-L868) distinguish router, image, filesystem, and capacity failures.
- The cataloged reference worker [`sandbox-libkrun/v0.4.3`](https://github.com/iii-hq/workers/releases/tag/sandbox-libkrun/v0.4.3) is [`a0d917f`](https://github.com/iii-hq/workers/commit/a0d917fab4a444e0e6eb2e1095a591c8c0fbcfc9); it registers via the same Rust SDK but [advertises 1.3](https://github.com/iii-hq/workers/blob/a0d917fab4a444e0e6eb2e1095a591c8c0fbcfc9/sandbox-libkrun/src/wire.rs#L20-L35). Its extra worker-hosting capabilities are not required for public ephemeral calls. [Pinned `code-runner` executes in process](https://github.com/iii-hq/workers/blob/513e07961aea569ec39fe22841b96dd5b7b2b05a/code-runner/README.md#L224-L241); it would not test this adapter.
- [`iii-sdk` 0.26.0](https://crates.io/crates/iii-sdk/0.26.0) is published. The [contract manifest](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/Cargo.toml) is not a published dependency. Review the resolved Cargo and image notices independently of engine packaging.

### Podman and NixOS

- The [Fabro area pin](../../../flakes/fabro-vm/flake.nix) resolves to [Podman 6.2.1](https://github.com/NixOS/nixpkgs/blob/24fa04fa841017cb27eb4c30b116ab36c6bc399d/pkgs/by-name/po/podman/package.nix). The [NixOS rootless test](https://github.com/NixOS/nixpkgs/blob/24fa04fa841017cb27eb4c30b116ab36c6bc399d/nixos/tests/podman/default.nix#L148-L184) supplies a user-session precedent. [Username mappings use privileged helpers](https://github.com/NixOS/nixpkgs/blob/24fa04fa841017cb27eb4c30b116ab36c6bc399d/nixos/modules/programs/shadow.nix#L264-L285); host-side `NoNewPrivileges` is not equivalent to the in-container control.
- [`CONTAINERS_CONF` skips normal drop-ins](https://github.com/podman-container-tools/podman/blob/v6.2.1/vendor/go.podman.io/storage/pkg/configfile/parse.go) but overrides and modules still need exclusion. [Subscription mounts](https://github.com/podman-container-tools/podman/blob/v6.2.1/vendor/go.podman.io/common/pkg/subscriptions/subscriptions.go#L188-L219) have a separate rootless lookup path. [Podman run](https://docs.podman.io/en/v6.2.1/markdown/podman-run.1.html) adds writable tmpfs by default even with `--read-only` unless `--read-only-tmpfs` is disabled. The [existing loader](../../../flakes/fabro-vm/scripts/fabro-sandbox-image-load.nix) is evidence for an OCI archive/digest verification pattern, not a security baseline.
- [`--timeout`](https://github.com/podman-container-tools/podman/blob/v6.2.1/docs/source/markdown/options/timeout.md) is enforced by conmon at container level. [`podman exec`](https://docs.podman.io/en/v6.2.1/markdown/podman-exec.1.html) has reserved CLI exit statuses and permits host env lookup for bare names. A CLI exit or attach close does not prove that a descendant stopped. A [Podman service socket](https://docs.podman.io/en/v6.2.1/markdown/podman-system-service.1.html#security) grants the service user's full Podman authority.

## Verification Gaps

| Claim not yet tested | Implementation evidence required |
| --- | --- |
| Router binding and both channel directions work with only the worker listener | Round-trip a binary file through the public RPCs on iii 0.26.0, including disconnect and deadline cases. |
| Podman wrapper, UID mapping, cgroup controllers, and private configuration apply together | Start the disposable NixOS fixture, show effective process/memory/CPU and mount controls, and verify it rejects unsafe configuration. |
| A request timeout, worker crash, and conmon deadline bound leftover work | Check descendant termination and container removal, including an unrelated-container sentinel and a restart without the old in-memory registry. |
| Confined file handling preserves contract semantics | Exercise all operations; verify traversal, symlink, byte budget, regex failure, and channel lifecycle behavior on the target kernel. |

See [architecture](design.md#architecture) for the decisions informed by this research.
