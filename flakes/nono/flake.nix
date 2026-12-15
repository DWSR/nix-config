{
  description = "nono capability-based sandbox package and reusable tool profiles";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";
  };

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;

      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = lib.genAttrs systems;

      pkgsFor = system: import nixpkgs { inherit system; };

      nonoVersion = "0.83.0";

      mkNono =
        pkgs:
        let
          src = pkgs.fetchFromGitHub {
            owner = "nolabs-ai";
            repo = "nono";
            tag = "v${nonoVersion}";
            hash = "sha256-YSCMlB8Nnas+yk7hNN7FOs/yy3BCAR1jlV2y6yvyZT4=";
          };
        in
        pkgs.rustPlatform.buildRustPackage {
          pname = "nono";
          version = nonoVersion;
          inherit src;

          cargoHash = "sha256-2qkodJHG7quyeenznJ95az9ieDzrJ8VHXwycNfQbFjE=";
          cargoBuildFlags = [
            "-p"
            "nono-cli"
          ];

          nativeBuildInputs = [
            pkgs.cmake
            pkgs.perl
            pkgs.pkg-config
          ];

          # nixpkgs 26.11's Rust hook forces aws-lc-sys to use a system
          # AWS-LC; provide it instead of letting the crate build its own.
          buildInputs = [
            pkgs.libiconv
            pkgs.aws-lc
            pkgs.zstd
          ];

          # Tests exercise network services, real keychain access, and
          # Seatbelt/Landlock kernel features unavailable in the Nix sandbox.
          doCheck = false;

          meta = {
            description = "Capability-based sandbox for AI agents using Seatbelt (macOS) and Landlock (Linux)";
            homepage = "https://github.com/nolabs-ai/nono";
            license = lib.licenses.asl20;
            mainProgram = "nono";
            platforms = lib.platforms.unix;
          };
        };

      profileModels = import ./profiles.nix { inherit lib; };
    in
    {
      # Reusable nono profile documents, keyed by profile name. Consumers pass
      # the rendered JSON path to `nono run --profile <path> -- <tool>`.
      profiles = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
        in
        lib.mapAttrs (name: model: pkgs.writeText "${name}.json" (builtins.toJSON model)) profileModels
      );

      lib = {
        inherit profileModels;
      };

      packages = forAllSystems (
        system:
        let
          nono = mkNono (pkgsFor system);
        in
        {
          inherit nono;
          default = nono;
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          nono = mkNono pkgs;
          profiles = lib.mapAttrs (
            name: model: pkgs.writeText "${name}.json" (builtins.toJSON model)
          ) profileModels;
        in
        {
          nono-package = pkgs.runCommand "nono-package-check" { } ''
            ${lib.getExe nono} --version | grep -q '${nonoVersion}'
            touch "$out"
          '';

          nono-profiles =
            pkgs.runCommand "nono-profiles-check"
              {
                nativeBuildInputs = [
                  nono
                  pkgs.jq
                ];
              }
              ''
                set -euo pipefail
                export HOME="$TMPDIR/home"
                mkdir -p "$HOME"

                ${lib.concatStringsSep "\n" (
                  lib.mapAttrsToList (name: profile: ''
                    nono profile validate ${profile} >/dev/null
                    nono profile show ${profile} --json --silent \
                      | jq -e --arg name ${lib.escapeShellArg name} '.name == $name' >/dev/null
                  '') profiles
                )}

                # Prove a future custom profile can inherit the vendored
                # registry profile by sibling name.
                cp ${profiles.pi} "$TMPDIR/pi.json"
                printf '%s\n' '{"meta":{"name":"pi-local"},"extends":["pi"]}' \
                  > "$TMPDIR/pi-local.json"
                nono profile show "$TMPDIR/pi-local.json" --json --silent \
                  | jq -e '.name == "pi-local" and (.filesystem.allow | index("$HOME/.pi"))' >/dev/null

                touch "$out"
              '';
        }
      );
    };
}
