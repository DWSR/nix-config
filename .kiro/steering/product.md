# Product Overview

`nix-config` is the maintainer's declarative configuration for a macOS-first
development workstation and the infrastructure that supports it. It brings the
daily working environment, build hosts, and service definitions under version
control so each can be reproduced and changed independently.

## Core Capabilities

- Recreate the workstation with a consistent shell, editor, and macOS desktop
  automation setup.
- Configure coding assistants, session memory, and local diagnostics as part of
  the development environment.
- Offload builds to dedicated Darwin and Linux builders and run workflow
  automation in a managed Linux guest.
- Define model routing and hosted applications alongside the tooling that uses
  them.

## Target Use Cases

- Restore the workstation or review a configuration change before switching to
  a new generation.
- Build and test a reusable feature independently, then check how it composes
  with the actual host profile.
- Operate builders and services with a shared configuration baseline while
  deploying each role on its own schedule.

## Value Proposition

Pinned inputs and declarative configuration make the intended state reviewable
and reproducible. Reusable modules keep behavior consistent across targets;
explicit host profiles keep differences in hardware, enablement, and deployment
visible.
