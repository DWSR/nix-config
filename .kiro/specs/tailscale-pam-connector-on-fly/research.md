# Research: tailscale-pam-connector-on-fly

## Summary

- Tailscale PAM uses the `tailzero` connector binary (`tsnet`) to bridge
  tailnet clients to PAM services. It authenticates to the PAM control plane
  with a connector token (`BORDER0_TOKEN`) or one-time invite code, and joins
  the tailnet using state under `--statedir`.
- Tailscale supports workload identity federation for node registration:
  `tailzero` exposes `--ts-id-fed-cid`/`--ts-id-fed-token` and corresponding
  `TS_ID_FED_CLIENT_ID`/`TS_ID_FED_TOKEN` env inputs for Tailscale identity
  federation. A Fly Machine can obtain a short-lived Fly OIDC JWT from the
  machine-local `/.fly/api` endpoint (`POST /v1/tokens/oidc` with a custom
  `aud`) rather than using a long-lived Tailscale OAuth client secret or auth
  key. Tailscale does not automatically discover Fly as an OIDC provider, so
  the connector needs a small startup wrapper to request the JWT and pass it to
  `tailzero`.
- The upstream `ghcr.io/borderzero/tailzero` image is multi-arch, runs with
  entrypoint `/tailzero`, and includes an Alpine userland, `/bin/sh`, and
  `curl`. Pinning this image by digest reuses the upstream beta packaging and
  provides the tools needed for the OIDC startup wrapper.
- The repository already has a complete Fly app declaration/runtime path:
  `fly-apps/*.nix` declarations evaluate through `flakes/fly/modules/fly-app.nix`,
  generate `apps.<system>.deploy-<app>`, and deploy with runtime-only
  `FLY_API_TOKEN`. SOPS app secrets are decrypted and staged by
  `flakes/fly/scripts/fly-app-reconcile.nix` before Fly deploy.
- A single connector Machine with one persistent volume is the minimal viable
  deployment. Tailscale recommends multiple connectors for HA in production;
  HA is out of scope for this connector-prerequisite spec.

## Research Log

### Tailscale PAM connector runtime

- Connector overview: a connector can serve multiple services; a service can
  use multiple connectors; each connector token is associated with one
  connector and has one active connection at a time. Token rotation uses
  multiple active tokens for the same connector.
  Source: https://tailscale.com/docs/privileged-access-management/connectors/overview
- Install guide: `tailzero` is a `tsnet` binary with a Linux/macOS installer,
  Docker/Kubernetes options, and a connector token or invite-code
  authentication requirement. It must reach the Tailscale PAM API/proxies and
  service origins over the network. Connector service is `tailzero` and can be
  checked/restarted with systemd on Linux.
  Source: https://tailscale.com/docs/privileged-access-management/connectors/install
- CLI reference: `tailzero start` is the default command. Important flags:
  `--hostname` for connector name, `--statedir` for state (default
  `/var/lib/tailzero`), `--border0-token` (or invite code), `--ts-auth-key`
  (required unless identity federation credentials are present),
  `--ts-id-fed-cid` (identity-federation client ID, required when
  `--ts-auth-key` is not set), and `--ts-id-fed-token` (identity-federation
  token, required when `--ts-auth-key` is not set). `tailzero status health`
  queries the local management socket and exits 0 when healthy and 1 otherwise.
  Source: https://tailscale.com/docs/privileged-access-management/reference/tailzero
- Ansible installation writes `BORDER0_TOKEN` to `/etc/border0/tailzero.env`
  (mode 0600), runs `tailzero` with `-hostname=<name> -statedir=/var/lib/tailzero`
  under systemd, and restarts on failure. This confirms the PAM connector token
  can be supplied as the `BORDER0_TOKEN` environment variable rather than argv.
  Source: https://tailscale.com/docs/privileged-access-management/connectors/install-ansible
- Inspecting the pinned current Linux binary (`v0.2-131-g6af3149` on
  2026-12-18) shows the flag/env bindings `ts-id-fed-cid` ->
  `TS_ID_FED_CLIENT_ID`, `ts-id-fed-token` -> `TS_ID_FED_TOKEN`,
  `ts-auth-key` -> `TS_AUTH_KEY`, and `border0-token` -> `BORDER0_TOKEN`.
  Even with identity federation configured, `tailzero` still requires a PAM
  connector token (or invite/cached state), so the PAM token remains separate
  from Tailscale node authentication.
- Built-in SSH server is enabled by default, listens only on the connector's
  Tailscale address, and is not exposed publicly on port 22. PAM services,
  grants, and policies are administered in Tailscale PAM and are outside this
  connector-only spec.
  Sources:
  https://tailscale.com/docs/privileged-access-management/how-to/access-ssh/built-in-ssh
  https://tailscale.com/docs/privileged-access-management/architecture-and-concepts
- HA guidance recommends at least two connectors per production service and
  notes existing sessions end if a connector goes down; clients reconnect to
  another available connector.
  Source: https://tailscale.com/docs/privileged-access-management/connectors/high-availability

### Fly OIDC and Tailscale workload identity federation

- Fly Machines can request short-lived OIDC tokens from the machine-local API:
  `curl --unix-socket /.fly/api -X POST "http://localhost/v1/tokens/oidc"
  --data '{"aud":"..."}'`. The response is a JWT with claims including
  `iss=https://oidc.fly.io/<org-slug>`, `sub=<org>:<app>:<machine>`,
  `org_name`, `app_name`, `machine_name`, `aud`, and a roughly 15-minute
  lifetime.
  Sources:
  https://docs.fly.io/security/openid-connect
  https://docs.fly.io/api/machines/tokens/request-an-oidc-token
- Tailscale workload identity federation lets cloud workloads authenticate to
  a tailnet or Tailscale API using provider-native OIDC tokens instead of
  Tailscale auth keys or OAuth clients. The tailnet admin configures a
  federated identity credential trusting the issuer and matching claims;
  node registration with `--client-id`/`--id-token` requires the `auth_keys`
  scope and tags matching the federated identity. Tailscale's automatic cloud
  token discovery supports AWS, GCP, Azure, and GitHub Actions; Fly is not in
  the supported-environment list, so the JWT must be passed manually.
  Source: https://tailscale.com/docs/features/workload-identity-federation
- Consequently the connector needs a startup wrapper to fetch a fresh Fly OIDC
  JWT with the Tailscale federated identity's audience and pass it via
  `TS_ID_FED_TOKEN` (environment, not argv). The token is short-lived and
  refreshed per process start; persistent `tailzero` state keeps node identity
  across restarts.

### Upstream image inspection

- On 2026-12-17 the `ghcr.io/borderzero/tailzero:latest` OCI index reported
  digest `sha256:9933f2123eb17a69f39fb4c6845061b8bfe2ac1fa71dcaeae787fd077181309a`
  with linux/amd64, linux/arm64, and linux/arm/v7 manifests. Revalidate before
  pinning in implementation; the binary version has since advanced.
- Image config: entrypoint `["/tailzero"]`, Alpine-based rootfs with
  `ca-certificates`, `curl`, `iptables`, and `iproute2`, and OCI description
  naming the installed Tailzero version. Using `image.existingImage` with the
  multi-arch digest matches the existing `mc-moodist`/`mc-pocket-id` pattern.
- The official Docker invocation passes `tailzero` flags directly as container
  arguments (`ghcr.io/borderzero/tailzero --border0-invite-code ...`). For Fly,
  an explicit `init.exec` wrapper invoking `/bin/sh -c` avoids inheriting the
  image's default Alpine CMD and keeps the OIDC logic reviewable in Nix.

### Repository boundaries and patterns

- `flake.nix` imports `fly-apps/` through `outputs.lib.mkFlyApps`, producing
  one `deploy-<file>` flake app per file. The generator requires ARM
  Darwin/Linux deploy hosts and emits a secret-free spec; the app runtime
  package is `fly-app-deploy`.
- `flakes/fly/modules/fly-app.nix` has open JSON `settings` and Machine `config`
  fields plus `machines.<name>.image.existingImage` or `.derivation`, and
  validates SOPS mappings without serializing plaintext.
- `fly-apps/pocket-id.nix` demonstrates the volume pattern: app settings
  `mounts` declares `source`/`destination`/`initial_size`/`snapshot_retention`;
  Machine config declares `mounts = [{ volume = "<name>"; path = "<path>"; }]`.
  `flakes/fly/scripts/fly-app-reconcile.nix` resolves declared volume names to
  Fly volume IDs before comparing/applying mounts.
- `secrets/README.md` and `.sops.yaml` define one encrypted file per enabled app
  at `secrets/fly/<fly-app-name>.yaml`, a dedicated age recipient per app, and a
  fail-closed `secrets/fly/[^/]+\.yaml$` guard with no recipients. An exact
  rule above the guard must add the app recipient.
- Existing root Fly checks cover the generic module/generator/runtime and a
  fixture; there is no root declaration check for the real `fly-apps/` entries.
  A focused evaluation check can be wired into the existing root Fly check
  without adding a new selector or changing the Fly runtime.
- No existing spec or module mentions `tailzero`/Tailscale PAM connectors.
  `personal-tailscale-service` owns macOS Tailscale Serve exposure only.

## Gap Analysis

| Requirement | Existing asset | Gap |
|---|---|---|
| 1 | Fly app declaration module, existing-image support, volume declarations | No `mc-tailzero` app declaration, pinned Tailzero image, or connector Machine |
| 2 | Open Machine `config` JSON and volume reconciliation | No wrapper/`tailzero start` command, state volume mapping, or guest/restart declaration for the connector |
| 3 | Fly OIDC endpoint and Tailscale identity federation support in `tailzero` | No startup wrapper, non-secret client ID/audience env, or Tailscale federated identity trust runbook |
| 4 | SOPS app store convention and pre-deploy staging runtime | No `mc-tailzero.yaml` store, `.sops.yaml` exact rule, or `BORDER0_TOKEN` mapping |
| 5 | Existing Fly test suite and check triggers | No real-app declaration test/docs for this connector |
| 6 | `deploy-<app>` command, token-only deployment runtime | No operator deploy/readiness gate for the connector |

## Key Decisions

- **Reuse existing Fly runtime unchanged**: it already covers image pinning,
  token-only deployment, SOPS staging, volume reconciliation, and idempotent
  Machine updates.
- **Use pinned upstream image**: avoids custom binary packaging and preserves
  upstream runtime userland; update is a digest bump after revalidating flags.
- **Authenticate Tailscale nodes with Fly OIDC identity federation**: request a
  fresh short-lived JWT at process start over `/.fly/api`; store only non-secret
  client ID/audience; never store a long-lived Tailscale OAuth client
  secret/auth key/static token.
- **Keep `BORDER0_TOKEN` separate in SOPS**: `tailzero` still requires a PAM
  connector token for the Tailscale PAM control plane; it is not Tailscale node
  authentication.
- **Single Machine + persistent volume**: connector identity/state must survive
  restarts; HA/multiple connectors are a later concern.
- **No services or public ingress**: the connector establishes outbound
  connectivity and serves tailnet clients through Tailscale PAM; no Fly ports
  are needed.
- **Operator-gated live steps**: PAM enablement, Tailscale federated identity
  trust, Fly app/token existence, age key storage, and online verification
  require external accounts/credentials; automated checks stay offline and
  pure.
