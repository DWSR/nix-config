# Requirements: sysupdate-rsync-ingress

## Introduction

Operators build Hephaestus updates on the workstation and currently copy the versioned root image, verity tree, and UKI to a local sysupdate source directory on the host. They need an SSH-free push workflow that rejects untrusted or oversized releases and confirms acceptance independently of the file-transfer result.

## Boundary Context

- **In scope**: Explicit tailnet-only push, signed release admission, bounded receiving storage, verification and publication as a versioned set, and operator-visible acceptance.
- **Out of scope**: Public/LAN/subnet-routed ingress, alternate or fallback transports, changes to the image boot chain and Nix remote-build transport, and automatic deployment orchestration.
- **Adjacent expectations**: The image builder still produces the A/B artifact triplet. The system updater retains ownership of installation, rollback, and reboot. Encryption in transit, not application-layer TLS, is the requirement for this direct-Tailscale deployment.

## Requirements

### Requirement 1: Tailnet-Only Transport

**Objective:** As a release operator, I want to push updates without SSH, so that upload access does not depend on shell access or a separate TLS certificate.

#### Acceptance Criteria

1. Where the ingress is explicitly enabled, the ingress shall accept rsync push and receipt requests over an encrypted, node-to-node Tailscale connection without SSH or application-layer TLS.
2. When a remote peer requests upload or receipt access, the ingress shall require authorization on the dedicated tailnet port and valid upload service credentials.
3. The ingress shall expose no upload or receipt listener on LAN or public interfaces.
4. If the configured Tailscale-only path is unavailable or cannot be verified, then the sender shall stop without attempting a connection outside that path.

### Requirement 2: Signed Release Admission

**Objective:** As a release operator, I want the receiver to require trusted release metadata before the upload, so that transport access alone cannot authorize an image.

#### Acceptance Criteria

1. If the pre-transfer release manifest is missing, oversized, malformed, unsigned, or not signed by a configured release signer, then the ingress shall reject the request before receiving artifact bytes.
2. When a release is submitted, the ingress shall require the signed manifest to bind the destination, one version, and exactly one root image, verity tree, and UKI by their expected basenames, exact upload lengths, and SHA-256 digests.
3. The ingress shall verify releases with public verification material; it shall not require the release-signing private key on a receiving host.

### Requirement 3: Bounded Staging

**Objective:** As a builder operator, I want image ingestion to stay within an explicit disk budget, so that an upload cannot consume the space that the host needs to operate.

#### Acceptance Criteria

1. If bounded staging is unavailable or available staging space cannot fit the complete declared upload, verification scratch space, and configured headroom, then the ingress shall deny admission before receiving artifact bytes.
2. The ingress shall enforce a hard storage boundary that confines upload writes even if the sender transmits more than the signed manifest declares.
3. While an upload, its publication, or incomplete-publication recovery is active, the ingress shall not admit another upload to that host.
4. When an upload fails or is interrupted before the release is complete, the ingress shall reclaim its unverified staging data without modifying previously accepted releases.

### Requirement 4: Verification and Publication

**Objective:** As a host operator, I want sysupdate to discover only complete, verified releases, so that a failed upload cannot become an installable update.

#### Acceptance Criteria

1. When the receiving side reports transfer success, the ingress shall verify the received set against the authenticated manifest and reject non-regular files, missing or extra files, and any size or digest mismatch.
2. The ingress shall make a release eligible for sysupdate discovery only once all three artifacts have been verified and published as one version. Upload credentials shall not permit changing published bytes.
3. If a new submission is not newer than the running or highest accepted version, then the ingress shall refuse publication. An exact retry of an accepted release shall return the original receipt without replacing files.
4. When the ingress restarts after interrupted publication, the ingress shall recover before admitting new uploads without making an unverified or incomplete version eligible.

### Requirement 5: Acceptance and Diagnostics

**Objective:** As a release operator, I want a reliable acceptance result, so that a successful rsync invocation cannot be mistaken for a successful update publication.

#### Acceptance Criteria

1. When a release has been durably published, the ingress shall expose a read-only receipt bound to that signed release and version.
2. If the sender cannot retrieve a matching receipt within its bounded wait, then the sender shall report acceptance as unconfirmed and exit unsuccessfully, even if rsync reported success.
3. When admission, verification, publication, or recovery fails, the ingress shall report the failed stage and actionable reason without exposing credentials.

### Requirement 6: Opt-In Integration

**Objective:** As the Hephaestus maintainer, I want to validate and enable ingress independently, so that existing host updates and remote builds are not disrupted.

#### Acceptance Criteria

1. While the ingress is not selected for a host, the host configuration shall retain its existing update source and builder access without enabling ingress listeners.
2. Where the ingress is selected on Hephaestus, the host configuration shall expose accepted releases to the existing three sysupdate transfers while preserving target partitions, UKI handling, update scheduling, and builder SSH behavior.
3. When an ingress upload is accepted, the ingress shall not itself trigger install or reboot.
4. The ingress shall provide a repeatable local VM validation that distinguishes accepted publication from rejection due to authentication, insufficient capacity, damaged content, interrupted transport, or interrupted publication.
5. When the ingress is disabled after opting in, the host configuration shall remove its listener and restore the previous source without deleting accepted releases or altering installed slots.
