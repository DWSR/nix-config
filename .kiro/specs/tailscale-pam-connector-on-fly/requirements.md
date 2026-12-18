# Requirements Document

## Introduction

This feature declares and verifies the Tailscale PAM connector (`tailzero`) as a
Fly.io app fully defined in this repository. The connector authenticates its
Tailscale node identity using short-lived Fly Machine OIDC tokens through
Tailscale workload identity federation rather than a long-lived Tailscale OAuth
token or auth key. See `brief.md` for the problem, approach, and scope. The
connector itself is the deliverable; PAM services, grants, policies, and
end-to-end SSH sessions are follow-on work.

## Boundary Context

- **In scope**: The `mc-tailzero` Fly app and `connector` Machine declaration,
  pinned upstream image, startup wrapper and Fly OIDC token request, Tailscale
  identity-federation configuration, `tailzero` command and state volume,
  dedicated SOPS store/rule/docs for `BORDER0_TOKEN`, operator runbook, focused
  declaration check, and operator-gated deploy/readiness verification.
- **Out of scope**: Enabling Tailscale PAM, creating the connector resource or
  token through the PAM API, Fly app/account creation or deletion, PAM services,
  SSH upstream targets, tailnet grants/policies, session recording, built-in
  SSH access tests, multiple-connector HA, token rotation automation, connector
  upgrades, custom image builds, Tailscale OAuth client/auth-key provisioning,
  and changes to `flakes/fly/` runtime code.
- **Adjacent expectations**: The operator supplies an existing Fly app
  `mc-tailzero`, a runtime `FLY_API_TOKEN`, a dedicated SOPS age key, a valid
  PAM connector token, and a Tailscale federated identity trusting the Fly OIDC
  issuer for the connector's Machine claims. The existing Fly app runtime
  handles image resolving, Fly CLI deploy, Machine reconciliation, and SOPS
  secret staging. Fly supplies the Machine OIDC token endpoint over
  `/.fly/api`; Tailscale PAM remains an external beta service.

## Requirements

### Requirement 1: Declarative Fly app for the connector

**Objective:** As a repository maintainer, I want the Tailscale PAM connector
Fly app fully declared in Nix, so that its identity, Machine, image, and volume
are reviewable and deployable from this repository.

#### Acceptance Criteria

1. When the repository's Fly app declarations are evaluated, the declaration
   shall define a Fly app named `mc-tailzero` with one logical Machine named
   `connector`.
2. The declaration shall use the existing Fly app module and generated
   `deploy-tailscale-pam-connector` flake app without adding connector-specific
   runtime or deployment code.
3. The declaration shall select the `ghcr.io/borderzero/tailzero` image by
   digest for the connector Machine.
4. The declaration shall declare a persistent `tailzero_state` volume source
   mounted at `/var/lib/tailzero` in the app settings and in the connector
   Machine configuration.
5. The declaration shall declare no Fly services, ports, or public ingress for
   the connector app.
6. If the declaration drifts from the required connector contract (for example
   a tag instead of a digest, a missing command, OIDC wrapper, or mount, a
   public service, a long-lived Tailscale auth credential, or a missing SOPS
   mapping), the repository declaration check shall fail with a named Tailscale
   PAM connector error.

### Requirement 2: Connector process and state

**Objective:** As an operator, I want the connector to run with a stable name,
persistent state directory, and restart behavior, so that it remains a stable
connector across deployments.

#### Acceptance Criteria

1. When the connector Machine starts, it shall execute a startup wrapper that
   obtains a Fly OIDC token and runs `/tailzero start --hostname mc-tailzero
   --statedir /var/lib/tailzero` through the Machine init configuration,
   overriding the image's default command line.
2. The connector process shall use `/var/lib/tailzero` as its state directory,
   matching the mounted volume path.
3. The connector Machine shall declare a minimal shared guest (1 CPU, 256 MB),
   primary region `yyz`, and an `on-failure` restart policy with bounded retries.
4. The connector Machine declaration shall retain the module-managed process
   group identity so repeat deployments reconcile the same logical Machine.
5. The declaration and checks shall not create PAM services, SSH grants,
   tailnet policies, upstream SSH targets, or built-in SSH configuration.

### Requirement 3: Tailscale authentication through Fly Machine OIDC

**Objective:** As an operator, I want the connector's Tailscale node identity to
authenticate with short-lived Fly OIDC tokens and Tailscale workload identity
federation, so that no long-lived Tailscale OAuth token or auth key is stored.

#### Acceptance Criteria

1. The declaration shall configure `tailzero` for Tailscale identity federation
   using its identity-federation client ID and OIDC ID token inputs rather than
   a Tailscale auth key or a long-lived Tailscale OAuth client credential.
2. At each connector process start, the startup wrapper shall request a fresh
   Fly Machine OIDC JWT from the Machine-local `/.fly/api` endpoint
   (`POST /v1/tokens/oidc`) with the configured Tailscale federated-identity
   audience, and shall pass that JWT to `tailzero` for Tailscale node
   authentication.
3. The requested OIDC token shall remain runtime-only: it shall not be written
   to the repository, SOPS store, Fly config, image, persistent volume,
   command-line arguments, or diagnostic output.
4. The declaration shall store only non-secret federated-identity configuration
   (client ID and audience) as plaintext environment values; no long-lived
   Tailscale OAuth client secret, auth key, or static ID token shall be
   declared or required in the repository, SOPS, or Fly secrets.
5. If the Fly OIDC token request fails or returns an empty token, the startup
   wrapper shall exit nonzero without falling back to a long-lived credential;
   the Machine restart policy may retry startup.
6. While the persistent state volume is intact, connector restarts shall retain
   the existing Tailscale node identity; when state is absent, a newly requested
   Fly OIDC token shall register the connector's node identity through the
   configured federated identity.

### Requirement 4: Connector PAM token through SOPS

**Objective:** As an operator, I want the Tailscale PAM connector token
encrypted at rest and injected at deploy time, so that the connector
authenticates to Tailscale PAM without plaintext in repository outputs; this
token is separate from Tailscale node authentication.

#### Acceptance Criteria

1. The declaration shall map environment variable `BORDER0_TOKEN` to the SOPS
   key `border0-token` in `secrets/fly/mc-tailzero.yaml`.
2. The repository `.sops.yaml` shall contain an exact creation rule for
   `secrets/fly/mc-tailzero.yaml` above the fail-closed Fly guard, addressed to
   a dedicated operator-provisioned age recipient for this app.
3. The repository shall contain no plaintext connector token in Nix
   declarations, generated specs, image inputs, documentation, or test fixtures.
4. When the existing Fly deploy runtime runs with SOPS enabled, it shall stage
   `BORDER0_TOKEN` through the existing pre-deploy secret staging path before
   deploying, without adding new secret-handling code.
5. If the SOPS file, age key, or declared secret value is missing or invalid,
   the deployment shall fail before Fly deploy and shall not report success.

### Requirement 5: Documentation and verification

**Objective:** As a repository maintainer, I want documented operator setup and
automated checks, so that the connector setup is repeatable and drift is caught.

#### Acceptance Criteria

1. `secrets/README.md` and an operator runbook document the `mc-tailzero` Fly
   app store, its dedicated age key location, the `BORDER0_TOKEN` to
   `border0-token` mapping, the PAM token source and rotation steps, and the
   Fly OIDC identity-federation prerequisites (Fly issuer, Tailscale client ID,
   audience, subject/claims, and required `auth_keys` scope/tags) without
   plaintext credential material.
2. An automated repository check shall evaluate the declaration and assert the
   app name, Machine startup wrapper and command, pinned image digest, volume
   and mount, absence of public services/ports, non-secret OIDC client
   ID/audience configuration, absence of long-lived Tailscale OAuth/auth-key
   credentials, SOPS mapping, and generated flake app output.
3. The automated check shall fail when any declared contract element drifts or
   is removed.
4. Evaluating the declaration shall require no `FLY_API_TOKEN`, no network
   access, and no decryption of the SOPS store.

### Requirement 6: Operator deploy and readiness verification

**Objective:** As an operator, I want to deploy the configured connector with
the repository command and verify it is live, so that later PAM service work
has a known-good connector.

#### Acceptance Criteria

1. Given an existing Fly app `mc-tailzero`, a runtime `FLY_API_TOKEN`, a
   `FLY_APP_SOPS_AGE_KEY_FILE`, an encrypted PAM connector token, and a
   Tailscale federated identity trusting the Fly OIDC issuer for the connector,
   the operator shall be able to run
   `nix run '.#deploy-tailscale-pam-connector'` to deploy the declared app.
2. A successful deployment shall reconcile one `connector` Machine with the
   `tailzero_state` volume attached, the pinned image, non-secret OIDC client
   ID/audience configuration, and the staged `BORDER0_TOKEN` secret, without
   staging a long-lived Tailscale OAuth/auth-key credential.
3. Readiness verification shall require the connector to report healthy via
   `tailzero status health --statedir /var/lib/tailzero` or show online in the
   Tailscale PAM Connectors view before the connector is reported ready.
4. If the connector is not healthy or online, the Fly OIDC token request fails
   or is rejected by Tailscale, or the PAM token is missing or rejected,
   readiness verification shall fail without claiming the connector is ready.
5. Readiness verification shall not require creating PAM services, grants,
   policies, or an end-to-end SSH session.
