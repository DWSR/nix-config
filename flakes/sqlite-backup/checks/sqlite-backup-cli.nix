{
  pkgs,
  lib,
}:
let
  litestreamFixture =
    (pkgs.writeShellScriptBin "litestream" ''
      echo "litestream fixture must not run in sqlite-backup-cli checks" >&2
      exit 1
    '').overrideAttrs
      (_: {
        version = "0.5.11";
      });
  testPkgs = pkgs.extend (
    _final: _prev: {
      litestream = litestreamFixture;
    }
  );
  manifestPath = ../tests/sqlite-backup/manifest.json;
  manifest = builtins.fromJSON (builtins.readFile manifestPath);
  databaseNames = map (database: database.name) manifest.databases;
  cli = import ../scripts/sqlite-backup-cli.nix {
    pkgs = testPkgs;
    inherit lib manifestPath;
  };
in
pkgs.runCommand "sqlite-backup-cli" { nativeBuildInputs = [ cli ]; } ''
  export HOME=$(mktemp -d)
  export XDG_STATE_HOME="$HOME/.local/state"

  sqlite-backup --help >help
  test -s help

  sqlite-backup list >names
  ${lib.concatMapStringsSep "\n" (name: "grep -qx ${lib.escapeShellArg name} names") databaseNames}

  touch $out
''
