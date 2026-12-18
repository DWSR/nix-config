# Brief: tailscale-pam-connector-on-fly

## Problem

Tailscale PAM authenticates and authorizes SSH sessions (and other privileged
sessions) through Tailscale identity and tailnet policy, but it cannot broker a
session until a Tailscale PAM connector (`tailzero`) is running on a host that
can reach the platform control plane and the target resources. The connector is
the prerequisite for any later PAM service, grant, or SSH policy work.

The connector also has to authenticate its Tailscale node identity to the
tailnet. That authentication must use a short-lived Fly Machine OIDC token
through Tailscale workload identity federation rather than a long-lived
Tailscale OAuth client credential or auth key.

## Current State

- `flakes/fly/` provides the reusable Fly app declaration module, image helpers,
  and token-authenticated deploy runtime.
- `fly-apps/` declares `mc-moodist` and `mc-pocket-id` with pinned container
  images, Fly Machine settings, volumes, and optional SOPS app secrets.
- `secrets/fly/` has the per-app SOPS store convention and a fail-closed
  `secrets/fly/...` creation-rule guard, but no Tailzero store or app token.
- No Tailscale PAM connector, `mc-tailzero` Fly app declaration, Fly OIDC
  identity-federation wiring, or connector declaration check exists in the
  repository.

## Desired Outcome

- `fly-apps/tailscale-pam-connector.nix` fully declares the connector Fly app
  `mc-tailzero`: its pinned image, one `connector` Machine, persistent state
  volume, startup command, guest/restart settings, non-secret OIDC federation
  configuration, and `BORDER0_TOKEN` SOPS mapping.
- The connector startup wrapper requests a fresh Fly Machine OIDC token from the
  machine-local `/.fly/api` endpoint and supplies it to `tailzero` for Tailscale
  identity-federation node authentication. No long-lived Tailscale OAuth client
  secret, auth key, or static ID token is stored in the repository, SOPS, Fly
  secrets, images, arguments, or logs.
- The existing Fly app generator exposes `nix run '.#deploy-tailscale-pam-connector'`
  on supported ARM deploy hosts without new runtime code.
- The connector PAM token is encrypted in a dedicated per-app SOPS store and
  staged by the existing deploy runtime; no plaintext token enters Nix outputs,
  specs, arguments, or logs.
- A focused declaration check fails if the app identity, image pin, command,
  OIDC token request, volume mount, no-public-service posture, or SOPS mapping
  drifts.
- An operator can configure the Fly OIDC trust in Tailscale, deploy the app, and
  verify the connector is online/healthy, after which separate PAM service,
  grant, and SSH work can target it.

## Approach

Reuse the existing Fly app module and deployment runtime as-is. Declare the
`mc-tailzero` app in `fly-apps/tailscale-pam-connector.nix` using the upstream
multi-arch `ghcr.io/borderzero/tailzero` image pinned by digest; that image
already contains the pinned `tailzero` binary, `/bin/sh`, and `curl`. Run one
Machine with an `init.exec` shell wrapper that requests a fresh Fly OIDC JWT
from `/.fly/api` (`POST /v1/tokens/oidc` with the configured Tailscale audience)
and executes `/tailzero start --hostname mc-tailzero --statedir
/var/lib/tailzero` with the federated client ID and ID token in the process
environment. Mount a persistent `tailzero_state` Fly volume at
`/var/lib/tailzero` and expose no public Fly services. Supply `BORDER0_TOKEN`
from a dedicated SOPS store through the existing pre-deploy secret staging path;
that token authenticates the connector to Tailscale PAM and is distinct from
Tailscale node authentication.

Rejected alternatives:

- Long-lived Tailscale OAuth client credentials or static auth key: the
  requested approach replaces these with per-Machine short-lived Fly OIDC JWTs
  and tailnet-side identity federation.
- Build a custom Nix OCI image around a downloaded `tailzero` binary: duplicates
  the upstream image, adds a moving beta binary hash, and must recreate the
  userland the connector expects.
- Use an invite-code exchange instead of a connector token: less stable for
  repeatable redeploys and rotation; the connector token is the durable PAM
  credential.
- Run without persistent state: loses the tsnet node identity on restarts or
  Machine replacement and complicates connector continuity.
- Deploy multiple connectors or configure PAM services/grants/policies now:
  broader than the connector prerequisite and tied to tailnet administration.

## Scope

- **In**: `mc-tailzero` Fly app declaration, pinned upstream image reference,
  one connector Machine and startup wrapper, Fly OIDC token request and Tailscale
  identity-federation flags/env, non-secret client ID/audience configuration,
  persistent `tailzero_state` volume and mount, SOPS store/rule/docs for
  `BORDER0_TOKEN`, focused declaration check, operator setup runbook, and
  operator-gated deploy/readiness verification.
- **Out**: Enabling Tailscale PAM, creating the connector resource/token
  through the PAM API, Fly app/account lifecycle, PAM services, SSH targets,
  tailnet grants/policies, session recording, built-in SSH access tests,
  multiple connector HA, token rotation automation, connector binary upgrades,
  custom image packaging, Tailscale OAuth client/auth-key provisioning, and
  runtime changes to `flakes/fly/`.

## Boundary Candidates

- `fly-apps/tailscale-pam-connector.nix`: the complete declarative Fly app,
  Fly OIDC startup wrapper, non-secret federation config, and SOPS mapping.
- `secrets/fly/mc-tailzero.yaml`, `.sops.yaml`, and `secrets/README.md`: the
  dedicated encrypted PAM connector token store, recipient rule, and operator
  runbook.
- `docs/tailscale-pam-connector.md`: operator instructions for the Tailscale
  federated identity trusting Fly OIDC, Fly app/token prerequisites, deploy,
  and readiness verification.
- `tests/fly-app/`: declaration evaluation and drift checks wired into the
  existing root Fly check set.

## Out of Boundary

- Tailscale PAM platform behavior, policy evaluation, session authorization,
  SSH session proxying, and connector control-plane availability.
- Provisioning or rotating the PAM connector token in the Tailscale admin
  console or API; the operator supplies the credential.
- Creating or deleting the Fly app or its organization-level resources.
- High availability across regions or multiple connector instances.

## Upstream / Downstream

- **Upstream**: Tailscale PAM beta (`tailzero` binary and PAM control plane),
  Tailscale workload identity federation trusting the Fly OIDC issuer
  (`https://oidc.fly.io/<org-slug>`), Fly Machine OIDC token endpoint
  (`/.fly/api` `POST /v1/tokens/oidc`), the pinned
  `ghcr.io/borderzero/tailzero` image, Fly.io app/registry/Machine APIs, the
  repository's existing Fly app runtime, SOPS/age operator key, and the existing
  Fly app `mc-tailzero`.
- **Downstream**: PAM services (including SSH), tailnet grants/policies, SSH
  client/browser access, session logs/recordings, and any later connector HA
  or rotation automation.

## Existing Spec Touchpoints

- **Extends**: none.
- **Adjacent**: `nix-module-for-fly-io-app` owns the Fly app module, deploy
  runtime, and SOPS staging contract reused unchanged; `personal-tailscale-service`
  owns macOS Tailscale Serve exposure and is unrelated to connector deployment.

## Constraints

- The Fly app declaration must use the repository's existing `fly-apps/`
  module and generated `deploy-<app>` flake app convention.
- Tailscale node authentication must use a fresh Fly Machine OIDC token with
  the Tailscale federated identity configuration; no long-lived Tailscale OAuth
  token, client secret, auth key, or static ID token may be stored or used.
- The OIDC token is short-lived and runtime-only: requested on each connector
  process start, kept out of disk/config/arguments/logs, and never committed.
- The connector image must be pinned by digest; built-in SSH and PAM policy
  behavior are out of scope for this spec.
- The PAM connector token (`BORDER0_TOKEN`) is a separate secret: encrypted at
  rest in SOPS, staged at deploy time, and never present in Nix store paths,
  generated specs, arguments, or diagnostics.
- The Fly app `mc-tailzero` must already exist before deployment; creating or
  deleting Fly apps remains an operator/Fly responsibility.
- Tailscale PAM, its identity-federation support, and the `tailzero` image are
  beta upstream dependencies; image digest, OIDC/identity-federation behavior,
  and command/config flags must be revalidated when the image pin moves.
