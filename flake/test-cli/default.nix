# Root-owned Rust CLI (`nix-config`) replacing the Python CI tooling scripts.
# `package` builds the binary and runs the crate's offline tests; `liveTests`
# compiles the same crate with the full tracked repository available through
# NIX_CONFIG_REPO so the live-layout integration assertions run against the
# real sources.
{ pkgs }:
let
  base = {
    version = "0.1.0";
    cargoLock.lockFile = ./Cargo.lock;
    meta = {
      description = "Repository CI tooling for the nix-config flake";
      mainProgram = "nix-config";
      platforms = pkgs.lib.platforms.unix;
    };
  };
  liveSrc = pkgs.runCommand "nix-config-live-src" { } ''
    mkdir -p $out/repo
    cp -R ${../..}/. $out/repo
    cp -R ${./.}/Cargo.toml ${./.}/Cargo.lock ${./.}/src ${./.}/tests $out/
  '';
in
{
  package = pkgs.rustPlatform.buildRustPackage (
    base
    // {
      pname = "nix-config";
      src = pkgs.lib.cleanSource ./.;
      nativeBuildInputs = [
        pkgs.bash
        pkgs.coreutils
        pkgs.git
      ];
      doCheck = true;
    }
  );

  liveTests = pkgs.rustPlatform.buildRustPackage (
    base
    // {
      pname = "nix-config-live-tests";
      src = liveSrc;
      NIX_CONFIG_REPO = "${liveSrc}/repo";
      nativeBuildInputs = [
        pkgs.bash
        pkgs.git
        pkgs.python3
      ];
      doCheck = true;
      meta = base.meta // {
        description = "Live repository layout tests for the nix-config CLI";
      };
    }
  );
}
