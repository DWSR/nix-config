{
  pkgs,
  lib,
}:
let
  pinned = pkgs.litestream;
  unstable = pkgs.unstable.litestream;
in
assert lib.assertMsg (
  pinned.drvPath == unstable.drvPath
) "litestream-runtime-pin: pkgs.litestream must be the exact pkgs.unstable.litestream derivation";
assert lib.assertMsg (lib.versionAtLeast pinned.version "0.5.7")
  "litestream-runtime-pin: the LTX backend requires Litestream 0.5.7+, got ${pinned.version}";
pkgs.runCommand "litestream-runtime-pin"
  {
    nativeBuildInputs = [ pinned ];
  }
  ''
    printf 'litestream %s %s\n' ${lib.escapeShellArg pinned.version} ${lib.escapeShellArg pinned.drvPath} > $out
  ''
