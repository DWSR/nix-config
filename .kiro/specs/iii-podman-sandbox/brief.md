# Brief: iii-podman-sandbox

## Request

> Create a spec for a custom iii worker. The worker is a sandbox adapter for podman so that untrusted code can be executed using podman containers. Other isolation mechanisms such as Kata or gVisor are out of scope. The worker must implement the sandbox interface.

## Problem

Trusted iii callers need to run code they do not trust without executing it in the iii engine, worker process, or Linux host context.

## Current State

The Fabro area packages iii 0.26.0 and the official worker catalog but has no Podman adapter. Fabro's existing container provider is separate: its Podman defaults grant access to the guest Nix store and daemon socket.

## Desired Outcome

A packaged Linux worker implements the complete public iii code-execution sandbox interface. A disposable private iii engine demonstrates that calls reach real Podman containers, that isolation controls apply, and that containers are reclaimed on success and failure.

## Approach

Build a separate `sandbox-podman` worker in the Fabro area. Bind it through iii's built-in sandbox router. Use a dedicated rootless Podman context, offline workloads, and an operator-controlled image catalog. Deliver a package, tests, and private-engine setup instructions, not a live service change.

## Scope

- **In**: The public `sandbox::*` code-execution interface: adapter discovery, catalog, one-shot runs, session lifecycle, exec, and file operations including byte channels. Package and verify on the Fabro area's `aarch64-linux` target.
- **Out**: Compose `worker::*` hosting; guest rollout; exposure through the deployed iii endpoint; changes to other worker or Fabro execution paths.

## Boundary Candidates

- Adapter: iii registration, wire compatibility, and request handling.
- Runtime: sandbox policy, container lifecycle, and sandbox-local execution and files.
- Delivery: reproducible package, private-engine setup guide, and disposable verification fixture.

## Out of Boundary

- Kata, gVisor, libkrun, alternative backends, and local execution fallback.
- Live guest or tailnet changes; public access, per-tenant authorization, and browser or Fabro migration.
- Caller-specified OCI references, runtime image pulls, network access, and host workspace mounts.

## Upstream / Downstream

- **Upstream**: The Fabro area's pinned iii engine and Podman package.
- **Downstream**: Trusted callers of the public sandbox API on an operator-controlled private engine.

## Existing Spec Touchpoints

- **Extends**: None.
- **Adjacent**: [`iii-engine-on-the-fabro-host`](../iii-engine-on-the-fabro-host/requirements.md) owns the deployed engine and official catalog. [`nix-built-container-for-default-fabro-environmen`](../nix-built-container-for-default-fabro-environmen/brief.md) owns the separate Fabro image and mounts.

## Constraints

Trust the operator, engine, images, and callers; treat submitted code and its data as untrusted. Use an isolated Podman account, configuration, and store. Podman shares the Linux kernel; this feature does not provide VM-grade isolation.
