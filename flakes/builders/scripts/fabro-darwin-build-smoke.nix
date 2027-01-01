{
  pkgs,
  clientKeyPath ? "/run/secrets/build-client-key",
  hostKeyPath ? "/run/secrets/build-host-key",
  machinesFile ? "/run/fabro-darwin-builders/machines",
  imageName ? "localhost/fabro-sandbox",
  digestFile ? "/run/fabro-sandbox/digest",
  podman ? "podman",
  storeRoot ? "/nix/store",
}:
let
  inherit (pkgs) lib;
  binary = (import ./builder-rust-package.nix pkgs) {
    FABRO_BUILD_SMOKE_DEFAULT_CLIENT_KEY = toString clientKeyPath;
    FABRO_BUILD_SMOKE_DEFAULT_HOST_KEY = toString hostKeyPath;
    FABRO_BUILD_SMOKE_DEFAULT_MACHINES = toString machinesFile;
    FABRO_BUILD_SMOKE_DEFAULT_IMAGE = imageName;
    FABRO_BUILD_SMOKE_DEFAULT_DIGEST = toString digestFile;
    FABRO_BUILD_SMOKE_DEFAULT_PODMAN = podman;
    FABRO_BUILD_SMOKE_DEFAULT_STORE_ROOT = toString storeRoot;
    nativeBuildInputs = [ pkgs.coreutils ];
  };
in
pkgs.runCommand "fabro-darwin-build-smoke"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p $out/bin
    makeWrapper ${binary}/bin/fabro-darwin-build-smoke $out/bin/fabro-darwin-build-smoke \
      --set-default FABRO_BUILD_SMOKE_CLIENT_KEY ${lib.escapeShellArg (toString clientKeyPath)} \
      --set-default FABRO_BUILD_SMOKE_HOST_KEY ${lib.escapeShellArg (toString hostKeyPath)} \
      --set-default FABRO_BUILD_SMOKE_MACHINES ${lib.escapeShellArg (toString machinesFile)} \
      --set-default FABRO_BUILD_SMOKE_IMAGE ${lib.escapeShellArg imageName} \
      --set-default FABRO_BUILD_SMOKE_DIGEST ${lib.escapeShellArg (toString digestFile)} \
      --set-default FABRO_BUILD_SMOKE_PODMAN ${lib.escapeShellArg podman} \
      --set-default FABRO_BUILD_SMOKE_STORE_ROOT ${lib.escapeShellArg (toString storeRoot)} \
      --prefix PATH : ${
        lib.makeBinPath [
          pkgs.coreutils
          pkgs.gnugrep
          pkgs.gawk
          pkgs.nix
        ]
      }
  ''
