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
}
// lib.optionalAttrs (system != "x86_64-darwin") {
  litestream-runtime-pin = import ./litestream-runtime-pin.nix {
    inherit pkgs lib;
  };
}
// lib.optionalAttrs (system == "aarch64-darwin" || system == "x86_64-darwin") {
  # The Home Manager pipeline fixture asserts launchd agents and the Darwin
  # platform gate, so it keeps its original Darwin-only selector.
  sqlite-backup-tests = import ../tests/sqlite-backup {
    inherit pkgs home-manager;
    realLitestream = if system == "aarch64-darwin" then pkgs.litestream else null;
  };
}
