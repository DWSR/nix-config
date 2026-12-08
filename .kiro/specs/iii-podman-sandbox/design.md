# Design: iii-podman-sandbox

## Overview

The stock iii router binds a Rust worker that drives a private local Podman CLI. One container owns each sandbox's processes and writable state within the [delivery scope](brief.md).

## Boundary Commitments

- **Owns:** [iii sandbox compatibility and file operations](requirements.md#requirement-1-iii-sandbox-compatibility) at the adapter seam; image policy, session handles, and owned-container cleanup at the Podman seam; area-local package, reference image, test fixture, and setup guide at the delivery seam.
- **Out of boundary:** The deployed engine, official worker catalog, Fabro provider and image, and AgentMemory runtime remain read-only dependencies or neighbors. See [brief non-goals](brief.md#out-of-boundary).
- **Allowed dependencies:** iii 0.26.0 router and Rust SDK, pinned Podman 6.2.1 and its Linux runtime, Nixpkgs and the Fabro area flake, and approved self-contained OCI images. No runtime registry or service socket dependency.
- **Revalidation triggers:** Re-run the public contract suite on iii or SDK changes. Re-run isolation and recovery tests on Podman, OCI runtime, kernel, account, image, and profile changes. Revisit the trust model before enabling egress, workspace mounts, or access from a shared engine.

## Architecture

```mermaid
flowchart LR
    Caller[Trusted caller] --> Router[Private iii sandbox router]
    Router --> Adapter[SDK adapter]
    Adapter --> Sessions[Policy and session controller]
    Sessions --> Podman[Local rootless Podman CLI]
    subgraph Container[One container per sandbox]
        Helper[Fixed sandbox helper] --> Workload[Untrusted code and files]
    end
    Podman --> Helper
    Adapter <--> Channels[Engine byte channels]
    Caller <--> Channels
```

| Layer | Choice | Dependency direction |
| --- | --- | --- |
| Engine edge | Rust `iii-sdk` `=0.26.0`; independently authored Serde models for contract 1.2 | Adapter translates wire types into validated session requests. The runtime does not import the SDK. |
| Execution | Local rootless Podman 6.2.1 CLI from the Fabro area pin | Session controller calls a concrete Podman driver. The driver accepts only typed policy, owned IDs, and the helper protocol. No backend abstraction or shell command builder. |
| Workload-side I/O | Fixed, non-root `sandbox-helper` from the same Cargo workspace | Helper and driver share typed frames. The helper does not know iii, channels, host paths, or the Podman store. |
| Packaging | `buildRustPackage`, locked dependencies and Nix-built reference image | The area fixture composes package, image, existing iii package, and a disposable NixOS node. |

## File Structure Plan

Paths in this table are relative to `flakes/fabro-vm/`. All are new except the two named flake/check files.

| Path | Responsibility |
| --- | --- |
| `sandbox-podman/{Cargo.toml,Cargo.lock}` | Locked Rust workspace for the worker and helper. |
| `sandbox-podman/src/{main.rs,wire.rs,adapter.rs,streams.rs}` | Startup, contract types, SDK registration/dispatch, and bounded engine channels, respectively. |
| `sandbox-podman/src/{policy.rs,session.rs,podman.rs,helper_wire.rs,lib.rs}` | Policy and catalog, session ownership, CLI driver, internal helper protocol, and shared module exports, respectively. |
| `sandbox-podman/src/bin/sandbox-helper.rs`, `sandbox-podman/src/helper/` | Guest entry point and keeper, exec, and workspace modules. |
| `sandbox-podman/tests/` | Wire, driver, and workspace fixture tests, including the SDK smoke client. |
| `sandbox-podman/{package.nix,image.nix,README.md}` | Worker package, offline reference image with manifest identity, and private setup guide. |
| `checks/iii-podman-sandbox.nix`, `tests/iii-podman-sandbox/` | Disposable NixOS fixture and public RPC, confinement, and recovery scenarios. |
| `flake.nix`, `checks/default.nix` | Add area-only Linux exports `packages.aarch64-linux.sandbox-podman`, `packages.aarch64-linux.sandbox-podman-image`, and `checks.aarch64-linux.iii-podman-sandbox`. No new inputs, root re-exports, or host composition. |

## Components and Interfaces

### Adapter: registration and wire contract

Start the private engine with the loopback worker manager and a top-level `sandbox` binding: `adapter: sandbox-podman`, `namespace: podman-sandbox`. Loopback alone does not authenticate other local users; use a host with only trusted local principals. The worker uses `III_URL`, `III_NAMESPACE` and `III_WORKER_NAME` for SDK connection and metadata (`podman-sandbox` namespace and `sandbox-podman` worker name in the reference setup). Register the fixed prefix `sandbox-podman::`, not the engine-owned `sandbox::` prefix. Call the public API in `default`; the router proxies to `podman-sandbox`. No sandbox-specific event or trigger registration is required.

`sandbox-podman::adapter::info({})` returns `adapter: sandbox-podman`, the package's `adapter_version`, `contract: {major: 1, minor: 2}`, and `features: []`. The public `sandbox::adapter::info` is the router envelope `{adapter, namespace, contract, info}`. Wait for non-null matching `info` and all operation registrations before declaring readiness. Do not register or advertise `worker::*` hosting.

The pinned [ephemeral schemas](https://github.com/iii-hq/iii/blob/93baa39a4bcd841bd66f2a8db4e6b9bc04d1f4a5/crates/iii-sandbox-contract/tests/fixtures/operation_schemas.json) govern field types, optionality, and responses. Policy limits below override reference-worker defaults, not the wire format.

| Suffix | Request and result contract |
| --- | --- |
| `catalog::list` | `{}` → `images` entries `{name, oci_ref, kind}`. Catalog key (`name`) is the only image selector; all operator-provisioned entries use `kind: custom`. |
| `create` | Image key and contract options `cpus`, `memory_mb`, `name`, `network`, `idle_timeout_secs`, `env` → `{sandbox_id, image}`. `name` is display-only; `network` omitted/false is offline; true is rejected. Session env is supplied only to workloads. |
| `list` | `{}` → `sandboxes` with handle, display name, image key, age, stopped marker, and exec progress, in-flight count, and free slots. No raw Podman IDs or non-owned inventory. |
| `stop` | `sandbox_id`, `wait` (default false) → `{sandbox_id, stopped}`. `wait:false` acknowledges retirement; `wait:true` requires confirmed reclamation. Retries against a remembered reclaimed handle return the stopped result. |
| `exec` | Handle and `argv`, `cmd` + `args`, or shlex `cmd`, plus optional base64 `stdin`, `env`, `timeout_ms`, `workdir` → `ExecResponse`. A nonempty `argv` takes precedence; split `cmd` only without explicit args. No implicit shell. Workdir defaults to `/` inside the sandbox. |
| `run` | Image key, `code`, `lang`, optional `files`, `env`, `stdin`, `timeout_ms`, `keep_sandbox` → `ExecResponse`, plus `sandbox_id` only when retained. Stage at workspace paths, then execute at `/workspace`. |
| `fs::ls`, `fs::stat` | Handle and path → `{entries}` or stat fields, including `is_symlink`. |
| `fs::mkdir`, `fs::rm` | Handle and path, mode/parents or recursive as applicable → `{created}` or `{removed}`. |
| `fs::chmod`, `fs::mv` | Handle and path/mode/optional UID/GID/recursive, or `src`, `dst`, `overwrite` → `{updated}` or `{moved}`. |
| `fs::grep`, `fs::sed` | Handle, pattern and pinned selection/matching options → bounded `{matches, truncated}` or `{results, total_replacements}`. Sed accepts exactly one of `path` and `files`. |
| `fs::read`, `fs::write` | Handle, path and write options → byte reader ref, metadata, optional `body` on read; `{bytes_written, path}` on write. Write accepts exactly one of `content` (UTF-8 or reader ref) and `content_b64`. |

`ExecResponse` contains `stdout`, `stderr`, `exit_code`, `timed_out`, `duration_ms`, `success`, `stdout_truncated`, and `stderr_truncated`. Normal exit, including nonzero, returns a result. On a confirmed timeout, return `timed_out: true`, `exit_code: null`, `success: false`, and no retained ID. Preserve exact normal exit values including 125–127. Treat a missing/malformed helper terminal status or a Podman transport failure as an infrastructure error, not a workload exit.

For byte I/O, use `engine::channels::create` and SDK binary reader/writer operations at the worker listener. A successful read snapshots bounded bytes and metadata from one open regular file. Return `content` as the reader ref even for empty and small text files; add `body` only for valid UTF-8 below 1 MiB. Feed the writer in a tracked, deadline-bound transfer independent of the handler reply so the caller can attach after receiving the ref. Write validates a reader-direction ref and accepts EOF only from a clean writer close, not local cancellation, timeout, or an aborted WebSocket. Channel aborts return `S218` on an outstanding call; after a read reply the incomplete transfer is detected by missing bytes or premature close, not a second RPC result. Never log channel keys or take a caller-provided channel endpoint URL.

### Policy and Podman driver

The operator's private configuration supplies the instance ID, UID/GID, private directories, engine binding, and catalog of immutable OCI manifest references and helper-compatible language mappings. Resolve approved keys to verified, preloaded local images in the same store; launch the verified local image ID with pull disabled. The reference ARM64 image contains the fixed helper, Python, and a POSIX shell, with no host mount dependencies. Its catalog entry supports `python` and `shell`; `node` or a custom interpreter is available only in a separately approved compatible image. No `lang` string or request-supplied `image` becomes a host executable or Podman option.

Require a dedicated static unprivileged Linux user with disjoint subordinate IDs, no sudo or rootful Podman socket access, and working cgroup v2 delegation through a systemd user session. Build a controlled child environment from an allowlist, including the needed NixOS wrappers and user bus, not the worker's inherited environment. Use an explicit private `CONTAINERS_CONF` and `CONTAINERS_STORAGE_CONF`, private HOME/XDG state, empty rootless `mounts.conf`, local graphroot/runroot, and no remote URL, config override, or modules. Apply the same context for preloading, inspection, execution, and cleanup. No state on Fabro's host share.

| Control | Effective policy |
| --- | --- |
| Identity and privilege | Rootless user namespace; fixed non-root workload UID/GID; all capabilities dropped; `no-new-privileges`; enforced seccomp and the host's enabled LSM. No privileged mode or passed host devices. |
| Namespace and connectivity | Private PID/IPC/UTS/cgroup namespaces and network mode `none`. No port publishing, host network, or user-configured mounts. The sandbox's private loopback is not host access. |
| Filesystem | Read-only image root, image-declared volumes ignored, implicit writable tmpfs disabled. `/workspace` and `/tmp` use separate size- and inode-limited tmpfs with `nosuid,nodev`; private `/dev/shm` is size-limited. Verify permitted OCI pseudo-filesystems and generated metadata separately from host data, daemon, and socket mounts. An image can include its own Nix store paths, not bind the host store. |
| Process invocation | Use the absolute local Podman binary with fixed argv and owned container IDs. Start a fixed keeper in the approved image, not its caller-controlled entrypoint. Pass staged requests to the fixed helper over bounded pipes. Only the helper invokes workload commands, inside the container. |
| Observability | No container workload log persistence or TTY. Register data-bearing adapter calls as non-observable. Worker logs event, duration, stage, opaque handle, and sanitized error category, not request, output, or CLI diagnostics containing submitted data. |

Verify rootless identity, config and store isolation, delegated controllers, and mounted policy with a harmless canary before registration. Inspect effective limits, mounts, namespaces, and the started keeper before releasing a container to a workload. Missing controls, an incompatible helper, or unknown inspection state fail closed. Re-verify per container; startup flags alone do not prove enforcement.

| Budget | v1 default and limit |
| --- | --- |
| CPU, memory, processes | 1 CPU and 512 MiB by default; request 1–2 CPUs and 128–1024 MiB. No additional swap. 128 PIDs per container. |
| Sessions and operations | At most 4 containers (including pending or unconfirmed cleanup), 1 exec/file operation per session, 4 active data-handler/stream permits total. Stop, list, and cleanup use a separate bounded control path. No unbounded queue. |
| Writable state | 64 MiB workspace, 16 MiB scratch, 8 MiB private shared memory; cap workspace and scratch inodes at 4,096 each. |
| Time | Default execution 10 s, positive `timeout_ms` up to 20 s. Default idle expiry 120 s, request 1–300 s. Absolute container lifetime at most 600 s, enforced by conmon independently of the worker. Use a 10 s combined create/start/inspect budget, 5 s per cleanup attempt, and 20 s per file operation/transfer; bound other Podman calls by the stage's remaining time. The test fixture can lower deadlines. |
| Data | 2 MiB of serialized JSON per adapter request/result, 1 MiB decoded stdin, 4 MiB per file transfer, 32 files in `run`, 64 KiB chunks on worker writes, and 128 KiB capture per exec stream. Bound tree walks to 4,096 entries and returned grep matches to 1,000; set truncation fields where defined, otherwise reject over-limit requests/results. |

Requests outside limits fail with a typed error, not a larger Podman cap. Drain excess output after capture fills; do not stop reading a pipe and stall the sandbox. The adapter limits its own work, not pre-dispatch allocations by the trusted private engine.

### Helper and workspace

- The helper accepts only typed keeper, exec, or file commands. For exec it frames stdout, stderr, and final status separately; the child does not inherit the helper's reporting stream, and the helper is non-dumpable. The worker validates frame type and size, and converts captured bytes to the contract text fields. A missing frame retires the session. Child code, args, stdin, `K=V` entries (or string-map env), and workdir are interpreted only in the running container. `exec` env overlays session env and the image baseline; neither is assigned to the helper process.
- Stage `run` files only at absolute sandbox paths under `/workspace`; reject duplicate targets and collisions with the reserved code entrypoint in that workspace. Stage the code and invoke the catalog interpreter under the same limits as session exec. Avoid host copies, archive extraction, bind mounts, or `podman cp` for caller-controlled paths.
- All `fs::*` operations run inside the container, rooted at a workspace directory descriptor. Constrain traversal and file opens with Linux `openat2` beneath that descriptor, no magic links, symlink traversal, or mount crossing. Mutations use descriptor-relative operations and validated final names, not string checks followed by path reopens. `ls` and `stat` can describe symlinks without following them; `rm` can unlink one. Do not open devices or block on named pipes. A write stages bounded bytes to a workspace temp entry and atomically publishes after successful completion.
- Preserve the pinned errno-to-wire categories, mode defaults, recursive flags, overwrite, pattern selection and result fields. Allow ordinary permission bits; UID/GID omitted or matching the sandbox identity are accepted, other ownership changes rejected with `S215`. Search and replace use a bounded Rust regex and glob matcher, with no shell interpolation. Honor the pinned literal/regex, glob, case, recursion, and first-only options.

## System Flows

```mermaid
stateDiagram-v2
    [*] --> Creating: reserve capacity
    Creating --> Active: validated keeper
    Creating --> Retiring: create or stage failure
    Active --> Active: exec or workspace operation
    Active --> Retiring: stop, expiry, unsafe failure, or no-keep run
    Retiring --> Reclaimed: absence confirmed
    Retiring --> Quarantined: cleanup unconfirmed
    Quarantined --> Reclaimed: reconciliation confirms absence
    Reclaimed --> [*]
```

- Registry entries pair an opaque UUID with one exact Podman ID, deadlines, slot state, and image key. Acquire one exclusive lock per private store; the instance ID is stable for that store. Assign an owned name and instance label before creation; reconcile partial creation by exact owned name/labels. Maintain a bounded in-memory reclaimed-handle cache; after restart an old handle is unknown.
- `run` reserves and uses the same lifecycle, staging and execution services as multi-call sessions. Retain only after a reported normal workload exit when requested. Timer, stop and completion paths retire via one transition; new operations cannot race onto a retiring session. Idle expiry applies when no operation is active; the absolute deadline applies even during a call.
- On retirement invalidate the handle, cancel and drain local helper/transfer tasks, remove the exact owned container with a bounded stop/force-remove policy, and confirm absence. Do not treat killing the Podman CLI or losing the SDK connection as cleanup. A cancelled caller wait does not cancel reclamation. The conmon deadline bounds workloads left after worker death; it does not replace removal.
- On restart, acquire the lock and reconcile only containers with the expected instance label and owned name in the private store before registration. No global prune. Unknown cleanup status consumes its reservation, closes admission to new work, and is retried with bounded backoff. Health and diagnostics name the failing control or stage. Stop and list remain available for recovery while the worker is connected.

## Error Handling

Use the pinned `{code: invocation_failed, message: JSON}` envelope with sandbox fields `{type, code, message, docs_url, retryable, fix, fix_note}`. Preserve router diagnostics rather than inventing public routes or codes.

| Case | Outcome |
| --- | --- |
| Invalid shapes, unsupported language or request for egress | `S001` with a safe corrective message. |
| Unknown handle, busy exec, retired handle | `S002`, `S003`, or `S004`, respectively. |
| Unapproved image / approved local image missing or mismatched | `S100` / `S101`. No pull. |
| File validation, path, type, write permission, matcher or channel error | Map to `S210`–`S218` by the pinned meanings, including aborted channels (`S218`). |
| Resource budget exceeded | `S400`; cap output with truncation flags where supported. |
| Podman/setup/transport failure or unconfirmed cleanup | `S300` with safe stage. Do not claim a process exit or successful stop. |
| Missing adapter, version mismatch, unbound router, missing operation | Engine `S301`, `S302`, `S303`, `S304`. |

## Testing Strategy

| Layer | Required evidence |
| --- | --- |
| Unit and fixture tests | Exact IDs and JSON shapes, every accepted exec/env form, error payloads, CLI policy and environment, validated and rejected limits, session races, helper exit status including 125–127, workspace traversal and bounded binary frames. Fake Podman only at driver-unit boundaries. |
| Disposable `aarch64-linux` NixOS check | Preload the reference image and start the private iii binding and real Podman. Exercise every public suffix plus info, including `run`, keep and stop, file mutations and binary channel round-trip, unread/aborted channels and expiry, missing image and unavailable worker. |
| Isolation and recovery in the same fixture | Inspect effective rootless namespaces, capabilities, `no-new-privileges`, cgroups and mounts; use harmless sentinels to test network and host-file denial, separation across sessions and from inherited Fabro-style mounts, and rejection of unsafe setup. Verify bounded output, workspace, processes and deadlines. Verify whole-session cleanup with a child process, idle expiry, conmon lifetime after a worker crash, restart reconciliation, and an unrelated-container sentinel. |
| Delivery | Build area artifacts from the pinned flake, run the Linux check, and validate the guide using the private setup. Report Linux builder/fixture failures explicitly; a fake or Darwin evaluation is not runtime proof. |

## Requirements Traceability

| Requirement | Design realization |
| --- | --- |
| 1.1, 1.2, 1.3, 1.4 | Adapter registration, pinned operation surface, policy validation, error mapping, private router test. |
| 2.1, 2.2, 2.3, 2.4, 2.5, 2.6 | Private catalog and image identity, session registry, lifecycle transitions, stop confirmation. |
| 3.1, 3.2, 3.3, 3.4, 3.5 | Typed exec and run flows, fixed in-container helper, independent deadlines, whole-container reclamation. |
| 4.1, 4.2, 4.3, 4.4 | Descriptor-rooted file API, bounded channels, byte and path checks. |
| 5.1, 5.2, 5.3, 5.4, 5.5 | Dedicated runtime, effective policy and budgets, preflight and fixture denials. |
| 6.1, 6.2, 6.3, 6.4, 6.5 | Retirement flow, owner reconciliation, fail-closed admission, redacted diagnostics. |
| 7.1, 7.2, 7.3 | Area package and image, disposable integration check, private setup guide. |
