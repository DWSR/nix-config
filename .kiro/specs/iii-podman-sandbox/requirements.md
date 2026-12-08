# Requirements Document

## Introduction

`sandbox-podman` is a custom iii sandbox adapter. See [brief.md](brief.md) for the request, supported target, and scope decisions.

## Boundary Context

Access to the private engine is the caller trust boundary: trusted callers can operate on any sandbox in that adapter instance. Sandbox IDs are handles, not credentials. Isolation applies to submitted workloads, not between mutually untrusted iii callers.

## Requirements

### Requirement 1: iii sandbox compatibility

**Objective:** As an iii caller, I want a compatible adapter behind the public sandbox router, so that I do not need a Podman-specific client.

#### Acceptance Criteria

1. When a private iii 0.26.0 engine binds the worker, the public `sandbox::adapter::info` call shall report the bound `sandbox-podman` adapter and its supported contract version and capabilities.
2. While the adapter is ready, the worker shall implement every public ephemeral operation of the pinned contract with its request, result, and error formats.
3. If an input is invalid or requests a capability forbidden by the documented policy, then the worker shall return a sandbox contract error without performing the requested operation.
4. If the Podman adapter is unavailable, then the sandbox path shall fail instead of falling back to another backend or host execution.

### Requirement 2: Image selection and sandbox sessions

**Objective:** As an iii caller, I want to create and manage a session using an approved image, so that I can keep workspace state across calls without sharing it between sessions.

#### Acceptance Criteria

1. When a caller lists the catalog, the worker shall return operator-approved image keys and their immutable image references in the contract response.
2. If an image key is unapproved or its approved local image is missing or mismatched, then the worker shall reject the request without pulling an image or starting a workload.
3. When `create` succeeds, the worker shall return an opaque sandbox ID for a new container with a fresh writable workspace.
4. When a caller lists sessions, the worker shall return only sessions tracked by that adapter instance with their contract lifecycle and execution fields.
5. If a call tries to use an unknown or retired sandbox ID for execution or file access, then the worker shall return a sandbox contract error.
6. When a `stop` call with `wait: true` succeeds, the worker shall have reclaimed the requested container and its workspace.

### Requirement 3: One-shot and session execution

**Objective:** As an iii caller, I want one-shot code runs and commands in a session, so that I can use the same sandbox API for either workflow.

#### Acceptance Criteria

1. When `exec` receives a valid command form and options from the pinned contract, the worker shall execute the command in the addressed container with the requested argument, input, environment, and working-directory semantics within policy limits.
2. When `run` receives a supported language and approved image, the worker shall stage the supplied code and files in a fresh workspace and execute the code in that container.
3. When a workload completes normally, the worker shall return contract stdout, stderr, exit status, duration, and truncation fields, including for a nonzero exit.
4. When a `run` completes, the worker shall reclaim its sandbox unless `keep_sandbox` is true and the execution terminated without an infrastructure failure or timeout; when retained, the response shall contain a usable sandbox ID.
5. When an execution times out, the worker shall retire the entire sandbox, including a previously kept session and any descendant workload processes, and return the contract timeout result once reclamation is confirmed.

### Requirement 4: Sandbox-local file operations

**Objective:** As an iii caller, I want the contract file operations to work on a sandbox workspace, so that inputs and artifacts can be exchanged without host mounts.

#### Acceptance Criteria

1. When a caller invokes `fs::ls`, `fs::stat`, `fs::mkdir`, `fs::rm`, `fs::chmod`, `fs::mv`, `fs::grep`, `fs::sed`, `fs::read`, or `fs::write` with valid workspace paths, the worker shall return the corresponding contract result.
2. When a caller reads a file, the worker shall supply the original bytes through a reader channel and include the contract inline UTF-8 body when eligible.
3. When a caller writes a file, the worker shall accept contract UTF-8, base64, and channel-reader inputs within the documented size limit.
4. If a path or symlink resolution would leave the addressed workspace, then the worker shall reject the operation without reading or modifying the out-of-workspace target.

### Requirement 5: Workload isolation and limits

**Objective:** As an operator, I want workloads confined to rootless Podman containers with bounded resources, so that submitted code receives no host authority.

#### Acceptance Criteria

1. When the worker starts a workload, the worker shall use a dedicated rootless Podman context isolated from Fabro's account, configuration, sockets, and storage.
2. While a workload runs, the worker shall deny network access and shall not expose host files, host credentials, host IPC, extra devices, or container-control sockets to it.
3. While a workload runs, the worker shall enforce unprivileged execution, no privilege escalation, a read-only image filesystem, and private bounded writable storage.
4. When a caller submits work, the worker shall enforce documented finite limits on CPU, memory, process count, concurrent sessions and operations, request and file bytes, captured output, and elapsed execution and session time.
5. If the worker cannot establish the required controls, then the worker shall refuse to admit workloads and report which control failed.

### Requirement 6: Cleanup and recovery

**Objective:** As an operator, I want failed or abandoned sandboxes reclaimed, so that they do not leave workloads or writable state behind.

#### Acceptance Criteria

1. When an idle or absolute session deadline expires, the worker shall make the session unavailable and reclaim its container and workspace.
2. If creation, staging, or an execution transport fails, then the worker shall reclaim the affected incomplete or tainted container and report failure.
3. When the worker restarts, the worker shall reclaim leftover containers it owns before accepting new work and shall leave unrelated containers untouched.
4. If reclamation cannot be confirmed, then the worker shall report an adapter error, retain the failed sandbox against capacity limits, and refuse new workloads until cleanup is confirmed.
5. When the worker logs an operation or failure, the worker shall omit submitted code, arguments, environment values, file contents, stream credentials, and execution output.

### Requirement 7: Packaging and verification

**Objective:** As the repo maintainer, I want a reproducible package and an isolated test, so that the adapter can be evaluated without changing the deployed services.

#### Acceptance Criteria

1. When the package is built for `aarch64-linux`, the Fabro area shall provide a pinned `sandbox-podman` artifact separately from the official iii worker catalog.
2. When the maintainer runs the disposable Linux integration test, the test shall exercise the public iii router with real Podman, verify the contract and observed isolation controls, and verify cleanup after normal completion, timeout, and worker restart.
3. When an operator follows the setup guide, the guide shall document how to provision the private runtime, preload a supported image, run a sandbox smoke test, and tear it down without modifying the live guest or published endpoint.
