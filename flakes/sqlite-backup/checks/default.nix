{
  pkgs,
  home-manager,
  system,
}:
let
  inherit (pkgs) lib;
in
{
  sqlite-backup-cli = import ./sqlite-backup-cli.nix {
    inherit pkgs lib;
  };
  litestream-runtime-pin = import ./litestream-runtime-pin.nix {
    inherit pkgs lib;
  };
}
// lib.optionalAttrs (system == "aarch64-darwin") {
  # The Home Manager pipeline fixture asserts launchd agents and the Darwin
  # platform gate, so it keeps its original Darwin-only selector.
  sqlite-backup-tests = import ../tests/sqlite-backup {
    inherit pkgs home-manager;
    realLitestream = pkgs.litestream;
  };
}
