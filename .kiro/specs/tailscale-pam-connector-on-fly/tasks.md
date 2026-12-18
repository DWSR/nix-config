# Implementation Plan

- [ ] 1. Provision connector prerequisites and encrypted credential
- [ ] 1.1 (P) Prepare the Fly app, PAM connector token, and Tailscale federated identity
  - Ensure the existing Fly app `mc-tailzero` exists in the target Fly
    organization and create or obtain a Tailscale PAM connector token for
    connector name `mc-tailzero` from the Tailscale admin console or PAM API.
  - Configure a Tailscale workload identity federated identity credential
    trusting the Fly OIDC issuer (`https://oidc.fly.io/<org-slug>`) with claims
    matching `mc-tailzero` (for example subject for `<org>:mc-tailzero:*` plus
    custom claims as needed), the required `auth_keys` scope and PAM tags, and
    record the non-secret client ID and audience for the declaration.
  - Store the PAM connector token in the operator password manager; do not write
    plaintext PAM token material or long-lived Tailscale OAuth/auth-key
    credentials into the repository.
  - Completed when the Fly app exists, an active PAM connector token is
    available, and the Tailscale federated identity trusts the Fly OIDC issuer
    with its non-secret client ID and audience recorded for configuration.
  - _Requirements: 3.1, 6.1, 6.2_
- [ ] 1.2 (P) Enroll the dedicated SOPS store and recipient
  - Generate a dedicated age identity for `mc-tailzero`, store its private key
    in 1Password (for example
    `op://Private/sops-age-key-fly-mc-tailzero/notesPlain`), and add its public
    recipient as `&fly_app_mc-tailzero` with an exact
    `secrets/fly/mc-tailzero\.yaml$` creation rule above the fail-closed Fly
    guard in `.sops.yaml`.
  - Create `secrets/fly/mc-tailzero.yaml` with the `border0-token` value
    encrypted to that recipient only, and verify decryption with the dedicated
    operator age key without committing plaintext.
  - Completed when `.sops.yaml` has the exact app rule and the store decrypts
    to the `border0-token` value with the dedicated age key.
  - _Requirements: 4.1, 4.2, 4.3_
  - _Depends: 1.1_
- [ ] 1.3 Document the connector store, OIDC trust, and rotation runbook
  - Extend `secrets/README.md` Fly app sections with `mc-tailzero`, its
    `secrets/fly/mc-tailzero.yaml` store, the `BORDER0_TOKEN` to `border0-token`
    mapping, dedicated age key location, PAM token source, and rotation
    procedure.
  - Add `docs/tailscale-pam-connector.md` with the operator prerequisites and
    runbook: Tailscale federated identity trusting the Fly OIDC issuer,
    non-secret client ID/audience values, `auth_keys` scope/tags, Fly app/PAM
    token setup, deploy command, `tailzero status health`/Connectors view
    verification, and confirmation that no long-lived Tailscale OAuth/auth-key
    credential is stored.
  - Completed when the docs identify the store/mapping/age key, the Fly OIDC
    trust configuration, deploy/readiness steps, and token rotation without
    plaintext credential material.
  - _Requirements: 3.3, 5.1_
  - _Depends: 1.2_

- [ ] 2. Declare the Tailscale PAM connector Fly app
- [ ] 2.1 Add `fly-apps/tailscale-pam-connector.nix`
  - Declare `flyApp.name = "mc-tailzero"`, `primary_region = "yyz"`,
    `kill_signal = "SIGTERM"`, `kill_timeout = 30`, and the persistent
    `tailzero_state` app mount at `/var/lib/tailzero` with `initial_size =
    "1gb"` and `snapshot_retention = 14`.
  - Declare logical Machine `connector` with pinned image
    `ghcr.io/borderzero/tailzero@sha256:9933f2123eb17a69f39fb4c6845061b8bfe2ac1fa71dcaeae787fd077181309a`
    (revalidate digest at implementation), shared 1 CPU / 256 MB guest,
    `on-failure` restart with 10 retries,
    `metadata.fly_process_group = "app"`, and Machine mount of `tailzero_state`
    at `/var/lib/tailzero`.
  - Declare non-secret Machine env `TS_ID_FED_CLIENT_ID` (Tailscale federated
    identity client ID) and `TAILZERO_OIDC_AUDIENCE` (Tailscale federated
    identity audience), and `init.exec` running `/bin/sh -c` with a fail-closed
    wrapper that POSTs `{"aud":"$TAILZERO_OIDC_AUDIENCE"}` to the machine-local
    `/.fly/api` `/v1/tokens/oidc` endpoint, exports the returned JWT as
    `TS_ID_FED_TOKEN`, and execs `/tailzero start --hostname mc-tailzero
    --statedir /var/lib/tailzero`.
  - Declare `flyApp.sops.defaultSopsFile = ../secrets/fly/mc-tailzero.yaml` and
    `secrets.BORDER0_TOKEN.key = "border0-token"`; declare no Tailscale OAuth
    client secret, `TS_AUTH_KEY`, `--ts-auth-key`, static ID token, services,
    ports, public ingress, plaintext PAM token, custom image build, or
    `flakes/fly` runtime changes.
  - Completed when module evaluation serializes the expected app, Machine,
    volume, OIDC env/wrapper, and SOPS spec and the root flake apps include
    `deploy-tailscale-pam-connector`.
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 1.5, 2.1, 2.2, 2.3, 2.4, 2.5, 3.1, 3.2, 3.3, 3.4, 3.6, 4.1, 4.4, 5.4_
  - _Depends: 1.2_

- [ ] 3. Verify the declaration and live connector readiness
- [ ] 3.1 Add the focused declaration evaluation check
  - Add `tests/fly-app/tailscale-pam-connector.test.py` (or an equivalent
    focused test) that evaluates `fly-apps/tailscale-pam-connector.nix` through
    the existing Fly module and checks the root flake app output.
  - Assert app name `mc-tailzero`, one `connector` Machine, pinned digest image,
    startup wrapper content (Fly OIDC `/.fly/api` token request, audience,
    fail-closed check, `TS_ID_FED_TOKEN` env export, and exact `tailzero start`
    command), non-secret `TS_ID_FED_CLIENT_ID`/`TAILZERO_OIDC_AUDIENCE` env,
    guest/restart/metadata settings, `tailzero_state` app/Machine mounts, SOPS
    store path and `BORDER0_TOKEN` -> `border0-token` mapping, absence of long-
    lived Tailscale auth credentials, public services/ports, or plaintext
    tokens, and presence of `deploy-tailscale-pam-connector` on supported ARM
    systems.
  - Wire the check into the existing root `fly-app-deploy` check command and
    include negative assertions/mutations that fail for a mutable tag, missing
    command/wrapper/mount, missing OIDC client ID/audience, added service/port,
    missing SOPS mapping, added `--ts-auth-key`/`TS_AUTH_KEY`, or long-lived
    OAuth credential; add no new flake check selector or runtime code.
  - Completed when the test passes against the declaration, each drift case
    fails with a named Tailscale PAM connector error, and the existing Fly check
    still builds.
  - _Requirements: 1.6, 3.1, 3.2, 3.3, 3.4, 5.2, 5.3, 5.4_
  - _Boundary: tests/fly-app, root Fly check_
  - _Depends: 2.1_
- [ ] 3.2 (P) Deploy and verify connector readiness
  - With operator `FLY_API_TOKEN` and `FLY_APP_SOPS_AGE_KEY_FILE`, run
    `nix run '.#deploy-tailscale-pam-connector'` and confirm the existing Fly
    runtime stages `BORDER0_TOKEN` and reconciles one `connector` Machine with
    the `tailzero_state` volume, pinned image, non-secret OIDC client
    ID/audience env, and no public services or long-lived Tailscale OAuth/auth-
    key credential.
  - Verify the connector appears online in the Tailscale PAM Connectors view
    and, where Machine exec/console is available, run
    `tailzero status health --statedir /var/lib/tailzero` inside the Machine and
    confirm exit status 0; confirm logs do not expose the OIDC JWT or PAM token;
    rerun the deploy command and confirm the same logical Machine/volume remains
    reconciled and the connector remains online.
  - Stop without claiming readiness if the Fly OIDC request fails/is rejected,
    the PAM token is missing/rejected, or the connector is not healthy/online;
    do not add PAM services, grants, policies, or SSH session tests.
  - Completed when operator evidence records deploy success, successful Fly
    OIDC/identity-federation authentication, online/healthy connector status,
    stable repeat deployment, no long-lived Tailscale credential, and no public
    ingress.
  - _Requirements: 2.1, 3.5, 3.6, 4.5, 6.1, 6.2, 6.3, 6.4, 6.5_
  - _Depends: 1.1, 1.2, 2.1, 3.1_
