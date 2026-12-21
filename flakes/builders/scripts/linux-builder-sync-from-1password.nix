{ pkgs }:
# linux-builder-sync-from-1password: refresh the Linux builder's encrypted
# secret stores from 1Password.
#
# This command is the builder-side counterpart of
# flakes/fabro/scripts/fabro-sync-from-1password.nix and
# flakes/builders/scripts/mac-builder-sync-from-1password.nix. It updates the
# builder store and the personal host store without minting, generating, or
# rotating a secret value:
#
#   * secrets/linux-builder.yaml — the builder host's store,
#     encrypted to the operator-provisioned `host_linux_builder` age
#     identity. It holds:
#       - builder-ssh-host-key: the Linux builder's OpenSSH host private key,
#         restored by sops-nix before sshd starts.
#       - builder-authorized-keys: newline-separated public keys of the
#         Fabro and personal-Mac Linux builder clients.
#       - builder-tailscale-oauth-secret: the Tailscale OAuth client secret
#         used by the linux-builder role module (flakes/builders/modules/
#         linux-builder.nix; the retained Lima guest config imports it).
#
#   * secrets/Brandons-MacBook-Pro.yaml — the personal Mac's SSH client key
#     for the Linux builder (reused from the mac builder's client key),
#     merged into the personal host's store and encrypted only to
#     `&host_personal`.
#
# Source material (design's `## Operator Provisioning` section):
#   builder age key          op://Private/sops-age-key-linux-builder/notesPlain
#   builder SSH host key     op://Infrastructure/Linux-Builder Host Key/private key?ssh-format=openssh
#   personal age key         op://Private/sops-age-key-personal/notesPlain
#   authorized public keys   op://Infrastructure/mac-builder authorized keys/notesPlain
#   Tailscale OAuth secret   op://Infrastructure/mac-builder Tailscale OAuth/Client Secret
#   personal client key      op://Infrastructure/mpbezzwylhzlupl7epao2mp5za/private key (reused from mac builder)
#
# Recipient handling: `.sops.yaml` intentionally carries an empty recipient
# list for the builder store because the real `host_linux_builder` public
# key does not exist until the operator provisions the age identity. This
# script derives that recipient from the operator-held private key with
# `age-keygen -y` and passes it to sops with `--age`; a config-only
# encryption therefore fails closed instead of committing a placeholder or
# writing a store that no operator key can decrypt.
#
# Semantics: every value is resolved (and every private key validated)
# before any write, so a missing or invalid input leaves both prior stores
# untouched. Plaintext and encrypted temporary files live in a mode-0700
# directory under secrets/ so the final `mv` is an atomic rename(2) on the
# destination filesystem.
#
# `OP_BIN` is a test seam that lets the fixture suite substitute a mock
# `op`; production runs use the pinned 1Password CLI from runtimeInputs.
#
# Exit codes:
#   0    success
#   1    not inside a git working tree, or invalid invocation
#   2    1Password CLI not authenticated (run `op signin`)
#   3    1Password URI not resolvable or a supplied value is invalid
#   4    sops encryption failed
let
  binary = pkgs.rustPlatform.buildRustPackage {
    pname = "linux-builder-sync-from-1password";
    version = "0.1.0";
    src = pkgs.lib.cleanSource ./linux-builder-sync-from-1password;
    cargoLock.lockFile = ./linux-builder-sync-from-1password/Cargo.lock;
    nativeBuildInputs = [ pkgs.git ];
  };
in
pkgs.runCommand "linux-builder-sync-from-1password" { nativeBuildInputs = [ pkgs.makeWrapper ]; } ''
  mkdir -p $out/bin
  makeWrapper ${binary}/bin/linux-builder-sync-from-1password $out/bin/linux-builder-sync-from-1password \
    --prefix PATH : ${
      pkgs.lib.makeBinPath [
        pkgs._1password-cli
        pkgs.age
        pkgs.coreutils
        pkgs.git
        pkgs.openssh
        pkgs.sops
      ]
    }
''
