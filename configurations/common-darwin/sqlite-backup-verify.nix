{
  inputs,
  pkgs,
  lib,
  config,
  username,
  ...
}:
# sqlite-backup-verify: root-only nix-darwin integration module that owns
# the activation-time verification of the operator's encrypted rclone
# configuration against the SQLite Backup module's Nix-declared
# destinations (R17.1 – R17.5). The backup area exports the verifier
# package; this module crosses the area boundary by reading the evaluated
# Home Manager config and ordering after the MCP SOPS bridge, so root
# composes it here.
#
# Two halves of this module:
#
# 1. `verifyScript` (`pkgs.writeShellApplication`, defined in the
#    `let` block below) — Task 5.1: declares the verification
#    program. Pure-read against the operator's environment: no
#    Keychain mutation, no rclone config rewrite, no remote I/O
#    beyond `rclone config encryption check` (in-memory decrypt) and
#    `rclone listremotes --long --json` (config enumeration only —
#    no calls to the remote endpoints themselves).
#
# 2. `system.activationScripts.postActivation.text` at
#    `lib.mkOrder 10000` (THIS BLOCK, Task 5.2) — the eval-time
#    conditional gate + invocation. Strictly later than
#    `mcp-sops-bridge`'s `lib.mkOrder 9999`, guaranteeing the
#    Keychain entries this script reads have already been populated
#    by the bridge's `security add-generic-password` calls earlier
#    in the same `postActivation` fragment.
#
# The script is invoked via `launchctl asuser $(id -u <user>) sudo
# -u <user> --set-home` so it runs in the operator's launchd domain.
# This mirrors home-manager's own nix-darwin activation pattern
# (`nix-darwin/default.nix:27-37` in the home-manager flake) and is
# necessary because `/usr/bin/security find-generic-password -s
# nix-config-secrets` (or whatever service the manifest dictates;
# the verify script reads the value from the rendered sqlite-backup
# manifest at runtime) only reads from the user-scoped login
# Keychain — a bare
# `sudo -u $username` from root's launchd domain would not have the
# user's Keychain unlocked. `--set-home` ensures `$HOME` is rewritten
# to the operator's home directory so `~/.config/rclone/rclone.conf`
# resolves correctly.
#
# Distinguished failure modes (R17.5) — each emits a categorized
# error to stderr and exits with a class-specific non-zero code so
# the activation log + any wrapper script can disambiguate:
#
#   exit 11  missing passphrase in Keychain (R17.5 missing-passphrase)
#   exit 12  rclone config file not found (R17.1, R17.5 missing-config)
#   exit 13  rclone config is plaintext (R17.2, R17.5 plaintext-config)
#   exit 14  rclone config encrypted but Keychain passphrase mismatch
#            (R17.5 passphrase-mismatch)
#   exit 15  one or more declared destinations missing from the
#            rclone config or have a mismatched backend type
#            (R17.3, R17.4)
#
# On success the script exits 0 silently — activation hooks should
# never spam stdout on the steady-state path.
#
# Dormant exemption (R17.6): the conditional
# `hmCfg.enable && hmCfg.databases != [ ]` is evaluated at
# module-eval time (Nix), NOT at activation runtime (bash). When
# the gate is false, `lib.mkOrder 10000` receives the empty string
# and the merged `postActivation.text` contains no verification
# fragment at all — `darwin-rebuild switch` never invokes the
# verification script and therefore never references
# `~/.config/rclone/rclone.conf`. This is what makes the dormant
# default (`enable = true; databases = [ ];`) survive on a host with
# no rclone config installed.
#
# Manifest contract (consumed via `argv[1]`, written by the HM
# module's `_manifestPath` renderer at
# `flakes/sqlite-backup/modules/sqlite-backup.nix`): the script reads
# `.rcloneConfigPath`, `.rcloneConfigPassphraseSecret`,
# `.archivePassphraseSecret`, `.keychainService`, `.rcloneConfigDestinations`
# (configured remotes only; synthetic `:local` is excluded), and `.databases[]` (for the
# referencing-database name in destination-missing errors). The
# manifest path itself is baked into the Nix store at HM render
# time, so any change to declared destinations re-renders the
# manifest and re-invokes verification on the next activation.
let
  hmCfg = config.home-manager.users.${username}.home.sqliteBackup;

  verifyScript = inputs.area-sqlite-backup.lib.mkVerifier { inherit pkgs; };
in
{
  # `lib.mkOrder 10000` places this fragment strictly after
  # `mcp-sops-bridge`'s `lib.mkOrder 9999` in the merged
  # `postActivation.text`. Ordering matters because this script
  # reads from the macOS Keychain entries that the bridge populates
  # via `security add-generic-password` — running before the bridge
  # would surface a spurious R17.5 missing-passphrase failure on
  # any switch where a referenced secret was newly added.
  #
  # The conditional gate is in NIX, not BASH — when
  # `hmCfg.enable && hmCfg.databases != [ ]` is false the merged
  # activation text contains no verification fragment at all (R17.6
  # dormant exemption). This is also what lets the module survive
  # on a host with `databases = [ ]` and an absent
  # `~/.config/rclone/rclone.conf`: `darwin-rebuild switch`
  # succeeds because the verification call is never emitted.
  system.activationScripts.postActivation.text = lib.mkOrder 10000 (
    if hmCfg.enable && hmCfg.databases != [ ] then
      ''
        echo "[sqlite-backup-verify] running R17 verification for ${toString (lib.length hmCfg.databases)} database(s)"
        launchctl asuser "$(id -u ${username})" sudo -u ${username} --set-home ${verifyScript}/bin/sqlite-backup-verify-rclone-config ${hmCfg._manifestPath}
      ''
    else
      ""
  );
}
