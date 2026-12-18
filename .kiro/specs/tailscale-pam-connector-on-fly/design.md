# Design Document

## Overview

Add one declarative Fly app, `mc-tailzero`, for the Tailscale PAM connector
(`tailzero`) whose Tailscale node authentication uses short-lived Fly Machine
OIDC tokens and Tailscale workload identity federation instead of a long-lived
Tailscale OAuth token or auth key. The design reuses the existing Fly app
module, `deploy-<app>` flake-app generator, and token-only deployment/SOPS
staging runtime. The app declaration, OIDC startup wrapper, and non-secret
federation configuration live entirely under `fly-apps/`, with the encrypted
PAM connector token in `secrets/fly/mc-tailzero.yaml` and a focused evaluation
test under `tests/fly-app/`.

### Goals

- Fully define the connector Fly app, Machine, image, volume, command, Fly OIDC
  startup wrapper, non-secret federated identity settings, and PAM credential
  mapping in repository configuration.
- Authenticate the connector's Tailscale node with a fresh Fly OIDC JWT at each
  process start; no long-lived Tailscale OAuth token/auth key is stored or
  required.
- Keep both secrets separated and runtime-safe: the short-lived OIDC token is
  runtime-only, and the PAM connector token is encrypted at rest in SOPS and
  staged by the existing runtime.
- Provide an automated declaration check that catches drift and an
  operator-gated deploy/readiness verification.
- Leave PAM services, grants, policies, SSH targets, and HA for follow-on work.

### Non-Goals

- Creating/enabling Tailscale PAM, creating connector tokens through the API,
  or creating/deleting the Fly app.
- Configuring PAM services, SSH grants/policies, upstream SSH servers, session
  recording, or built-in SSH behavior.
- Provisioning Tailscale OAuth client credentials, auth keys, or static OIDC
  tokens.
- Packaging a custom connector image, automating connector upgrades, PAM token
  rotation, or multi-connector high availability.
- Changing `flakes/fly/` module/runtime behavior or adding a new flake check
  selector.

## Boundary Commitments

### This Spec Owns

- `fly-apps/tailscale-pam-connector.nix`: app identity `mc-tailzero`, settings,
  one `connector` Machine, pinned image digest, startup wrapper and command,
  non-secret OIDC federation env, volume mount, guest/restart settings, and SOPS
  mapping.
- `secrets/fly/mc-tailzero.yaml` plus the exact `.sops.yaml` rule and
  `secrets/README.md` runbook additions for the PAM connector token.
- `docs/tailscale-pam-connector.md`: operator runbook for the Fly OIDC
  federated identity trust, Fly app/token prerequisites, deploy, and readiness
  verification.
- `tests/fly-app/tailscale-pam-connector.test.py` (or equivalent focused test)
  wired into the existing root Fly check and its drift assertions.
- Operator-gated deployment/readiness verification using the generated
  `deploy-tailscale-pam-connector` command.

### Out of Boundary

- Tailscale PAM account/policy/service management, SSH target configuration,
  built-in SSH use, and client/SSH end-to-end flow.
- Tailscale OAuth client/auth-key provisioning or long-lived token storage.
- Fly app creation/deletion, Fly organization/registry/volume provisioning
  policies, and Fly runtime changes.
- Connector HA, autoscaling, multiple machines/regions, PAM token rotation
  automation, and image auto-upgrades.

### Allowed Dependencies

- Existing `flakes/fly` module and deploy runtime (including `fly-app-deploy`,
  `fly-app-publish`, `fly-app-reconcile`, and SOPS staging).
- Existing `fly-apps/` convention and pinned root nixpkgs/flake inputs.
- Existing SOPS/age convention in `.sops.yaml` and `secrets/README.md`.
- Upstream `ghcr.io/borderzero/tailzero` multi-arch image pinned by digest
  (includes `/bin/sh` and `curl` used by the startup wrapper).
- Tailscale workload identity federation and `tailzero` identity-federation
  inputs (`--ts-id-fed-cid`/`--ts-id-fed-token` or
  `TS_ID_FED_CLIENT_ID`/`TS_ID_FED_TOKEN`).
- Fly Machine OIDC token endpoint exposed through `/.fly/api`
  (`POST /v1/tokens/oidc`).
- Operator-supplied Fly app `mc-tailzero`, `FLY_API_TOKEN`, dedicated age key,
  PAM connector token, and Tailscale federated identity configuration.

### Revalidation Triggers

- Upstream `tailzero` image digest, entrypoint, userland, or CLI flags change.
- Tailscale identity-federation flags/env or workload identity federation node
  registration behavior changes.
- Fly Machine OIDC endpoint path/request/claims or `/.fly/api` availability
  changes.
- Tailscale PAM connector token environment variable or auth flow changes.
- Fly Machine API `init.exec`, volume mount, or restart semantics change.
- Repository Fly app module/runtime or SOPS staging contract changes.
- Tailscale PAM HA requirements become part of this feature's scope.

## Architecture

### Existing Architecture Analysis

`fly-apps/*.nix` supplies attrset modules evaluated by `mkFlyApps` with the
open JSON Fly app module. The generator emits one `deploy-<name>` flake app per
declaration, targeting a single Fly app and using the existing deploy runtime.
The reconciler renders settings into a runtime `fly.toml`, deploys the selected
image with `flyctl`, then reconciles every declared Machine through the Fly
Machines API, resolving declared volume names to Fly volume IDs. SOPS mappings
are serialized as encrypted file references plus environment-name-to-key maps;
the deploy runtime decrypts and stages values before Fly deploy.

### Architecture Pattern & Boundary Map

```mermaid
graph LR
  Trust[Tailscale federated identity trusts Fly OIDC issuer] --> Tailscale[Tailscale control plane]
  App[fly-apps/tailscale-pam-connector.nix] --> Eval[Fly app module eval]
  Eval --> Spec[Secret-free app spec]
  Eval --> Command[deploy-tailscale-pam-connector]
  Command --> Runtime[Existing fly-app-deploy runtime]
  Spec --> Runtime
  FlyToken[Runtime FLY_API_TOKEN] --> Runtime
  AgeKey[Runtime age key] --> Runtime
  Runtime --> PAMSecret[Stage BORDER0_TOKEN]
  Runtime --> Fly[Fly CLI + Machines API + volume]
  Fly --> Machine[Connector Machine]
  PAMStore[secrets/fly/mc-tailzero.yaml] --> PAMSecret
  Machine --> FlyOIDC[Fly Machine OIDC token endpoint /.fly/api]
  Machine --> Tailzero[tailzero start wrapper]
  FlyOIDC -->|short-lived JWT| Tailzero
  Tailzero --> Tailscale
  Tailzero --> PAM[Tailscale PAM control plane]
```

Dependency direction: the operator configures the tailnet federated identity and
PAM token store; Nix evaluates only secret-free configuration; the existing
runtime stages the PAM token and reconciles Fly; at runtime the Machine fetches
its own short-lived Fly OIDC JWT and uses Tailscale identity federation for node
authentication, while using the staged PAM connector token for the PAM control
plane.

### Technology Stack

| Layer | Choice | Role |
|---|---|---|
| Declaration | Nix + existing `fly-apps` module | App/Machine/volume/SOPS/OIDC env and wrapper |
| Container | Pinned `ghcr.io/borderzero/tailzero` image | Upstream `tailzero`, `/bin/sh`, and `curl` |
| Tailscale auth | Fly Machine OIDC JWT + Tailscale identity federation | Short-lived node authentication with no stored Tailscale OAuth/auth key |
| PAM credential | SOPS/age store + existing runtime staging | Encrypted `BORDER0_TOKEN` at rest, runtime env injection |
| Deployment | `nix run '.#deploy-tailscale-pam-connector'` + existing runtime | Token-authenticated Fly deploy and reconciliation |
| Verification | Focused Nix/module evaluation test + operator health/online check | Catch config drift and verify live connector readiness |

## File Structure Plan

### New Files

- `fly-apps/tailscale-pam-connector.nix` — Complete `mc-tailzero` Fly app
  declaration (settings, Machine, image, startup wrapper, OIDC env, mount, SOPS
  mapping).
- `secrets/fly/mc-tailzero.yaml` — Operator-created SOPS ciphertext for
  `border0-token` encrypted to the app recipient.
- `docs/tailscale-pam-connector.md` — Operator runbook for Fly OIDC/Tailscale
  federated identity setup, prerequisites, deploy, and readiness checks.
- `tests/fly-app/tailscale-pam-connector.test.py` — Offline evaluation/drift
  check for the declaration and generated flake app.

### Modified Files

- `.sops.yaml` — Add the dedicated recipient anchor and exact
  `secrets/fly/mc-tailzero\.yaml$` rule above the fail-closed Fly guard.
- `secrets/README.md` — Document the `mc-tailzero` store, age key location,
  PAM token source/rotation, and `BORDER0_TOKEN` mapping.
- `flake/outputs.nix` — Wire the focused declaration test into the existing
  root Fly check command (no new selector/runtime).

### Existing Files Referenced

- `flakes/fly/modules/fly-app.nix` — App/Machine schema, volume/image/SOPS
  validation; unchanged.
- `flakes/fly/lib/fly-apps.nix` — Generates `deploy-tailscale-pam-connector`;
  unchanged.
- `flakes/fly/scripts/fly-app-reconcile.nix` — SOPS staging, Fly deploy,
  volume name resolution and Machine reconciliation; unchanged.
- `fly-apps/default.nix` — Automatically imports the new `fly-apps/*.nix`
  entry through `import ../fly-apps`; no edit required unless import list is
  explicit.

## Components and Interfaces

| Component | Domain | Intent | Requirements |
|---|---|---|---|
| Connector app declaration | Nix configuration | Define app, Machine, image, wrapper, OIDC env, volume, PAM secret mapping | 1.1-1.6, 2.1-2.5, 3.1-3.6, 4.1, 4.4, 5.4 |
| Fly OIDC startup wrapper | Machine runtime | Fetch fresh Fly OIDC JWT per start and run `tailzero` with identity federation | 2.1, 3.1-3.6 |
| Connector PAM SOPS store | Secrets | Hold encrypted PAM connector token with dedicated app recipient | 4.2-4.5, 5.1 |
| Declaration check | Tests | Catch drift in app/Machine/wrapper/OIDC/secret/ingress contract | 1.6, 5.2-5.4 |
| Operator deploy/readiness | Operations | Configure trust, deploy with existing runtime, verify online/healthy | 3.5, 4.5, 6.1-6.5 |

### Connector App Declaration

Declared shape in `fly-apps/tailscale-pam-connector.nix` (the OIDC client ID and
audience are non-secret operator values; the displayed placeholders are
illustrative):

```nix
{
  flyApp = {
    name = "mc-tailzero";

    settings = {
      primary_region = "yyz";
      kill_signal = "SIGTERM";
      kill_timeout = 30;

      mounts = [
        {
          source = "tailzero_state";
          destination = "/var/lib/tailzero";
          initial_size = "1gb";
          snapshot_retention = 14;
        }
      ];
    };

    machines.connector = {
      config = {
        # Non-secret Tailscale workload-identity-federation inputs:
        # client ID from the Tailscale federated identity credential, and
        # audience used in the Fly OIDC token request.
        env = {
          TS_ID_FED_CLIENT_ID = "<tailscale-federated-identity-client-id>";
          TAILZERO_OIDC_AUDIENCE = "<tailscale-federated-identity-audience>";
        };

        # Fresh Fly Machine OIDC JWT per start -> tailzero identity federation.
        # Token goes into the environment (TS_ID_FED_TOKEN), not argv or disk.
        init.exec = [
          "/bin/sh"
          "-c"
          ''
            set -eu
            TOKEN=$(curl -fsS --unix-socket /.fly/api \
              -X POST "http://localhost/v1/tokens/oidc" \
              -H "Content-Type: application/json" \
              --data "{\"aud\":\"$TAILZERO_OIDC_AUDIENCE\"}")
            [ -n "$TOKEN" ]
            export TS_ID_FED_TOKEN="$TOKEN"
            exec /tailzero start \
              --hostname mc-tailzero \
              --statedir /var/lib/tailzero
          ''
        ];

        guest = {
          cpu_kind = "shared";
          cpus = 1;
          memory_mb = 256;
        };

        restart = {
          policy = "on-failure";
          max_retries = 10;
        };

        metadata.fly_process_group = "app";

        mounts = [
          {
            volume = "tailzero_state";
            path = "/var/lib/tailzero";
          }
        ];
      };

      image.existingImage =
        "ghcr.io/borderzero/tailzero@sha256:9933f2123eb17a69f39fb4c6845061b8bfe2ac1fa71dcaeae787fd077181309a";
    };

    sops = {
      defaultSopsFile = ../secrets/fly/mc-tailzero.yaml;
      secrets.BORDER0_TOKEN.key = "border0-token";
    };
  };
}
```

- Revalidate the image digest at implementation time; keep the multi-arch index
  digest pinned, never a mutable tag. The image supplies `/bin/sh` and `curl`
  for the wrapper.
- `settings.mounts` creates/declares the Fly volume;
  `machines.connector.config.mounts` attaches it by stable volume name; the
  existing reconciler resolves the name to the Fly volume ID.
- No `services`, `http_service`, `ports`, or public ingress entries are
  declared.
- `init.exec` overrides the image entrypoint/CMD so the connector always runs
  the wrapper regardless of the base image's inherited CMD.
- `TS_ID_FED_CLIENT_ID` and `TAILZERO_OIDC_AUDIENCE` are non-secret values from
  the Tailscale federated identity configuration; `tailzero` consumes the
  client ID and the wrapper-exported `TS_ID_FED_TOKEN`. No `--ts-auth-key`,
  `TS_AUTH_KEY`, Tailscale OAuth client secret, or static ID token is declared.
- `BORDER0_TOKEN` remains the separate Tailscale PAM connector token staged from
  SOPS; it authenticates the connector to Tailscale PAM, not the Tailscale node
  identity.
- `metadata.fly_process_group = "app"` follows the existing single-process app
  pattern and keeps module-managed Machine identity.

### Fly OIDC Startup Wrapper and Tailscale Identity Federation

- Each Machine process start requests a new Fly OIDC JWT through the
  machine-local unix socket: `POST /.fly/api /v1/tokens/oidc` with
  `{"aud":"<TAILZERO_OIDC_AUDIENCE>"}`. Fly issues a short-lived JWT (about 15
  minutes) whose claims include the Fly issuer, org/app/Machine identity, and
  the requested audience.
- The wrapper fails closed (`set -eu`, curl `-f`, non-empty check): an HTTP,
  socket, network, or empty response exits nonzero; the Machine restart policy
  may retry. There is no fallback to a long-lived Tailscale OAuth token, auth
  key, or static ID token.
- The JWT is placed in `TS_ID_FED_TOKEN` in the `tailzero` process environment
  and never written to disk, configuration, volume state, argv, or logs. The
  persistent state directory holds only normal Tailscale node state; token
  lifetime is short and refreshed on the next start.
- Tailscale must have a federated identity credential trusting the Fly OIDC
  issuer (`https://oidc.fly.io/<org-slug>`) and matching the connector Machine's
  claims (subject/claims for org `mc-tailzero` and app; audience as configured
  by Tailscale), with the `auth_keys` scope and tags required by the PAM
  integration. The client ID and audience are non-secret and recorded in the
  operator runbook/declaration env.
- `tailzero` consumes the federated client ID and ID token for node
  registration (`TS_ID_FED_CLIENT_ID`/`TS_ID_FED_TOKEN`, equivalent to
  `--ts-id-fed-cid`/`--ts-id-fed-token`). The persistent volume keeps node
  identity across restarts; if state is absent a newly requested Fly OIDC JWT
  re-registers the node through the same federated identity.

### PAM Connector Token Store and Runtime Staging

- `.sops.yaml` gets an exact rule before the fail-closed guard:

  ```yaml
  - path_regex: secrets/fly/mc-tailzero\.yaml$
    key_groups:
      - age:
          - &fly_app_mc-tailzero age1...
  ```

  The recipient is operator-provisioned; its private key lives outside the
  checkout (1Password, suggested item
  `op://Private/sops-age-key-fly-mc-tailzero/notesPlain`).
- `secrets/fly/mc-tailzero.yaml` contains only the SOPS envelope with key
  `border0-token`; no plaintext value is committed.
- The declaration's `flyApp.sops.secrets.BORDER0_TOKEN.key = "border0-token"`
  serializes only the encrypted file path and key map into the secret-free app
  spec. At deploy time the existing reconciler decrypts on the deploy host,
  stages `BORDER0_TOKEN` through one `flyctl secrets import --stage --app
  mc-tailzero` call, then deploys; Fly injects it into the connector process
  environment. This is the PAM control-plane token, not Tailscale node auth.

### Declaration Check

Test contract (run offline with no Fly token/network/age key):

- Evaluate the app module over `fly-apps/tailscale-pam-connector.nix` and assert:
  - `name == "mc-tailzero"` and one logical Machine `connector`;
  - image is `existingImage` starting with `ghcr.io/borderzero/tailzero@sha256:`
    and contains no mutable tag;
  - `init.exec` invokes `/bin/sh -c` with a wrapper that requests
    `/.fly/api` `/v1/tokens/oidc` using the configured audience, fails on an
    empty/failed request, exports `TS_ID_FED_TOKEN` from the response, and execs
    `/tailzero start --hostname mc-tailzero --statedir /var/lib/tailzero`;
  - `env` contains non-secret `TS_ID_FED_CLIENT_ID` and
    `TAILZERO_OIDC_AUDIENCE` values, and no `TS_AUTH_KEY`, Tailscale OAuth
    client secret, static token, or `--ts-auth-key`/`--ts-id-fed-token` argv
    value is declared;
  - `guest` is shared/1 CPU/256 MB and restart is `on-failure`/10;
  - `settings.mounts` declares `tailzero_state` at `/var/lib/tailzero`, and
    Machine config mounts `tailzero_state` at `/var/lib/tailzero`;
  - `sops.defaultSopsFile` points to `secrets/fly/mc-tailzero.yaml` and
    `sops.secrets.BORDER0_TOKEN` maps to `border0-token`;
  - `settings`/Machine config have no `services`, `http_service`, or `ports`,
    and the rendered spec contains no plaintext PAM token or JWT;
  - root flake apps expose `deploy-tailscale-pam-connector` for the supported
    ARM systems.
- Wire this test into the existing root `fly-app-deploy` check command inside
  `flake/outputs.nix` so existing `tests/fly-app/**` and `fly-apps/**` CI
  triggers cover it without adding a selector.
- Include negative fixture assertions (or generated mutations) for drift:
  pinned tag vs digest, missing command/wrapper/mount, added service/port,
  missing SOPS mapping, missing OIDC audience/client ID, added `--ts-auth-key`
  or long-lived OAuth secret/config.

## Data Flow and Error Handling

1. Operator configures the Tailscale federated identity credential trusting the
   Fly OIDC issuer for `mc-tailzero`, creates the existing Fly app `mc-tailzero`,
   creates a PAM connector token, and encrypts it in
   `secrets/fly/mc-tailzero.yaml`.
2. Nix evaluation renders the secret-free app spec (including non-secret client
   ID/audience env and the OIDC wrapper command) and
   `apps.<arm-system>.deploy-tailscale-pam-connector` without network/token.
3. Operator runs the deploy command with `FLY_API_TOKEN` and
   `FLY_APP_SOPS_AGE_KEY_FILE`.
4. Existing runtime stages `BORDER0_TOKEN`, applies app settings with `flyctl`,
   and reconciles the declared Machine and volume through Fly APIs.
5. Connector starts the wrapper, requests a fresh Fly OIDC JWT from
   `/.fly/api` with the configured audience, exports `TS_ID_FED_TOKEN`, and runs
   `/tailzero start --hostname mc-tailzero --statedir
   /var/lib/tailzero` with `TS_ID_FED_CLIENT_ID`; Tailscale validates the JWT
   against the federated identity trust and registers/authenticates the node.
6. Connector uses `BORDER0_TOKEN` for the Tailscale PAM control plane and appears
   online. Operator verifies Connectors view online and/or
   `tailzero status health --statedir /var/lib/tailzero` exits 0 inside the
   Machine; rerunning deploy keeps the same logical Machine/volume and healthy
   connector.

Failure handling:

- Missing/invalid SOPS file, age key, or secret value fails before Fly deploy
  through the existing runtime; no success is reported.
- Fly OIDC endpoint failure or empty token makes the wrapper exit nonzero; the
  Machine restart policy retries, and there is no long-lived credential
  fallback.
- Tailscale federated-identity mismatch/rejection or PAM token rejection prevents
  the connector from becoming online; readiness verification fails and stays
  incomplete/blocked.
- Fly/organization/auth/Machine/volume failures propagate nonzero from the
  existing runtime; no rollback is claimed.
- Diagnostics must not include the OIDC JWT or PAM token values.

## Security Considerations

- The PAM connector token exists only in the operator's password manager, the
  SOPS ciphertext, the runtime decrypt directory (existing private handling),
  and Fly's secret store; it never enters Nix outputs, image inputs, command
  arguments, tests, or docs.
- The Fly OIDC JWT is short-lived and runtime-only: fetched per process start
  from the machine-local unix socket, passed via environment, and never written
  to disk, image, config, volume, argv, or logs. No long-lived Tailscale OAuth
  client secret or auth key is stored or required.
- The Tailscale client ID and audience are non-secret identifiers declared as
  plaintext env and documented; they cannot authenticate without a matching
  Fly-signed OIDC JWT and the configured tailnet federated identity trust.
- The Fly app exposes no public services or ports; connector traffic is
  outbound to Tailscale PAM/tailnet and no Fly ingress is opened.
- The persistent volume holds connector Tailscale node state and may contain
  node identity material; treat Fly volume snapshots accordingly. State loss is
  recoverable with a fresh Fly OIDC token but creates a new node identity/state.
- Upstream image is pinned by digest and revalidated when bumped; no mutable
  `latest` tag is used in the declaration.
- Single connector is a deliberate availability ceiling: add a second
  connector/volume or region when HA requirements demand it.

## Requirements Traceability

| Requirement | Design coverage | Components | Verification |
|---|---|---|---|
| 1.1-1.5 | `fly-apps/tailscale-pam-connector.nix` app/Machine/volume/image/no-ingress shape | Connector app declaration | Declaration check |
| 1.6, 5.2-5.4 | Offline declaration test + drift assertions wired into existing Fly check | Declaration check | Automated check |
| 2.1-2.5 | `init.exec` wrapper, state path/mount, guest/restart/region, process-group metadata, no PAM config | Connector app declaration | Declaration check + operator deploy |
| 3.1-3.6 | Fly OIDC request wrapper, `TS_ID_FED_*` env, fail-closed retry, volume-backed node identity | OIDC startup wrapper + declaration | Declaration check + operator deploy |
| 4.1-4.5 | SOPS mapping, exact `.sops.yaml` rule, no plaintext PAM token, existing staging | SOPS store + declaration | Declaration check + SOPS rule/secret inspection |
| 5.1 | `secrets/README.md` and operator runbook for store/OIDC trust/rotation | Store docs + runbook | Documentation review |
| 6.1-6.5 | `deploy-tailscale-pam-connector` + online/health readiness gate, no long-lived Tailscale credential | Operator deploy/readiness | Operator-gated live verification |

## Testing Strategy

- **Automated offline check**: evaluate the declaration and root flake app
  output; assert all contract fields including the Fly OIDC wrapper, non-secret
  env, absence of long-lived Tailscale auth credentials, and negative drift
  cases. No Fly account, network, token, or age key.
- **Existing Fly runtime tests**: `nix flake check --no-build 'path:.?dir=flakes/fly'`
  and focused Fly checks remain unchanged; declaration test is wired into the
  existing root Fly check.
- **Operator-gated live gate**: configure Tailscale federated identity, deploy
  to existing `mc-tailzero` with runtime Fly token and age key; verify one
  connected volume-backed Machine, staged PAM token, no long-lived Tailscale
  OAuth/auth-key secret, successful Fly OIDC exchange/identity-federated node
  registration, healthy/online connector, and stable repeat deployment. Do not
  expand to PAM service/grant/SSH end-to-end testing in this spec.
