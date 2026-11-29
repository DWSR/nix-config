{ config, lib, ... }:
{
  # Dormant per-host scaffold for the SQLite Backup module. The module
  # is enabled with no databases and no rclone destinations, which (per
  # design.md §"Per-host Scaffolds" and requirements 1.2 / 1.3) creates
  # no runtime agents and requires no archival passphrase. Per-host
  # divergence (real rclone destinations and database entries) lands in
  # this file in follow-up PRs.
  home.sqliteBackup = {
    enable = true;
    rcloneDestinations = { };
    databases = [ ];
  };

  # Root personal wiring for the two backup passphrases. The backup area
  # stays generic; this host composes the MCP `home.mcp` option and routes
  # both passphrases through the existing sops → 1Password → macOS
  # Keychain bridge (R7.1, R7.2, R7.3). `mkDefault` keeps per-host
  # overrides (for example a different 1Password vault) in control.
  home.mcp.keychainSecrets = {
    ${config.home.sqliteBackup.archivePassphraseSecret} =
      lib.mkDefault "op://Private/sqlite-backup-archive/passphrase";
    ${config.home.sqliteBackup.rcloneConfigPassphraseSecret} =
      lib.mkDefault "op://Private/sqlite-backup-rclone-config/passphrase";
  };
}
