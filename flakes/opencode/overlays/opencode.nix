# OpenCode pinned package and nono sandbox runtime.
{ opencode, fenix }:
final: _prev: {
  # nono: capability-based sandbox for AI agents (nolabs-ai/nono, Apache-2.0).
  # Published to crates.io as `nono-cli`; the binary is `nono`. Pinned to 0.69.0
  # because nixpkgs-unstable only ships 0.43.1.
  #
  # Requires rustc ≥1.95 (workspace rust-version). Neither stable nixpkgs
  # (1.91.1) nor unstable (1.94.1) satisfies this; we use fenix's toolchainOf
  # to pull exactly 1.95.0 via makeRustPlatform, mirroring the pattern already
  # used in flakes/home-base/overlays/zellij-plugins.nix.
  #
  # macOS build inputs:
  #   - Security, CoreFoundation: keyring apple-native + security-framework
  #   - cmake, perl: aws-lc-rs C build
  #   - libiconv: transitive dep of several crates on darwin
  nono =
    let
      fenixPkgs = fenix.packages.${final.stdenv.hostPlatform.system};
      rustToolchain = fenixPkgs.toolchainOf {
        channel = "1.95.0";
        # sha256 of https://static.rust-lang.org/dist/channel-rust-1.95.0.toml
        sha256 = "sha256-gh/xTkxKHL4eiRXzWv8KP7vfjSk61Iq48x47BEDFgfk=";
      };
      rustPlatform = final.makeRustPlatform {
        inherit (rustToolchain) cargo rustc;
      };
    in
    rustPlatform.buildRustPackage rec {
      pname = "nono";
      version = "0.69.0";

      src = final.fetchFromGitHub {
        owner = "nolabs-ai";
        repo = "nono";
        tag = "v${version}";
        hash = "sha256-1mGgjAirmwUl8UK8qK1ztHA4PD5IkNPqiOrwagLhJLU=";
      };

      cargoHash = "sha256-2jg4fvbMjGRwPJODl1AKaEhPfjNwJr05IFbDqzr/PpU=";

      # Build only the CLI binary from the Cargo workspace.
      cargoBuildFlags = [
        "-p"
        "nono-cli"
      ];

      # Tests exercise network services, real keychain access, and
      # Seatbelt/Landlock kernel features unavailable in the Nix sandbox.
      doCheck = false;

      nativeBuildInputs = [
        final.cmake
        final.perl
        final.pkg-config
      ];

      # nixpkgs 26.11's Rust hook forces aws-lc-sys to use a system
      # AWS-LC; provide it instead of letting the crate build its own.
      buildInputs = [
        final.libiconv
        final.aws-lc
      ];

      meta = {
        description = "Capability-based sandbox for AI agents using Seatbelt (macOS) and Landlock (Linux)";
        homepage = "https://github.com/nolabs-ai/nono";
        license = final.lib.licenses.asl20;
        mainProgram = "nono";
        platforms = final.lib.platforms.unix;
      };
    };

  # OpenCode pinned to the anomalyco fork via that repo's own Nix packaging:
  # the `opencode` flake input's packages.<system>.opencode, built from its
  # nix/opencode.nix + nix/node_modules.nix. This replaces overriding nixpkgs'
  # `opencode` derivation. Because the packaging is version-matched to the
  # source, we normally no longer hand-maintain:
  #   - the node_modules `outputHash` (the fork ships it per-platform in
  #     nix/hashes.json; flake.lock pins the source), or
  #   - the `--filter`-dropping node_modules buildPhase override. That existed
  #     only to make the root-workspace `prettier` devDep land for the older
  #     nixpkgs build machinery; by v1.16.2 the build-time prettier import was
  #     removed and prettier moved into packages/opencode, so it is moot.
  # Bun selection is platform-split. OpenCode's package.json pins
  # `packageManager: "bun@1.3.14"` and upstream's nix/opencode.nix relaxes
  # that check to a warning, so only the compiler behavior matters:
  #   * darwin keeps the minimally-overridden prebuilt 1.3.14 binary package
  #     (`opencodeBun` below) — the combination the darwin hosts build and
  #     smoke-test today.
  #   * linux deliberately uses the repo nixpkgs bun 1.3.13. Every nixpkgs
  #     bun is patchelf'd by autoPatchelfHook (a ~85-char /nix/store ELF
  #     interpreter instead of upstream's 26-char path), and bun 1.3.14's
  #     `bun build --compile` mishandles such a patched template on
  #     linux-aarch64: the produced standalone SIGSEGVs inside the dynamic
  #     loader before main (observed as upstream's in-build smoke test
  #     exiting 139 in the fabro guest; 1.3.13 compiles working standalones
  #     from the same patched template). See
  #     https://github.com/NixOS/nixpkgs/issues/520383 (bun segfaults, the
  #     patchelf'd-template root cause) and
  #     https://github.com/anomalyco/opencode/issues/26846 (opencode smoke
  #     test exit 139).
  # Bumps: change the `opencode` input ref in flake.nix + `nix flake update
  # opencode`; revisit `opencodeBun` only if the new tag's build floor or
  # nixpkgs Bun state changes, and re-verify the linux build in the guest
  # (pre-flight: `nix build .#nixosConfigurations.fabro-vm.pkgs.opencode-pinned`
  # from the streamed tree).
  #
  # `version` is pinned to the release version because the upstream packages
  # output bakes a "+<rev>" suffix (node_modules.nix sets
  # `${packageJson.version}+${rev}`); this keeps the derivation name and
  # `opencode --version` identical to the release version.
  #
  # The three local modifications below all run after the node_modules build,
  # so none invalidates the in-repo node_modules hash, and all survive
  # configurePhase's node_modules copy (which overlays only node_modules dirs,
  # not src).
  opencode-pinned =
    let
      opencodeBunVersion = "1.3.14";
      opencodeBunSources = {
        "aarch64-darwin" = final.fetchurl {
          url = "https://github.com/oven-sh/bun/releases/download/bun-v${opencodeBunVersion}/bun-darwin-aarch64.zip";
          hash = "sha256-2LliIYKK1vl6x6wKt+lYcjQa92MAHogD6CZ2UsJlJiA=";
        };
        "x86_64-darwin" = final.fetchurl {
          url = "https://github.com/oven-sh/bun/releases/download/bun-v${opencodeBunVersion}/bun-darwin-x64-baseline.zip";
          hash = "sha256-PjWtb1OXGpg0v55nhuKt9ytfGSHMmpxf3gc9KXKUQHY=";
        };
        "aarch64-linux" = final.fetchurl {
          url = "https://github.com/oven-sh/bun/releases/download/bun-v${opencodeBunVersion}/bun-linux-aarch64.zip";
          hash = "sha256-on/7Y6gxA3WDbg1vZorhf6jY0YuIw3yCHGUzGXOhmjs=";
        };
        "x86_64-linux" = final.fetchurl {
          url = "https://github.com/oven-sh/bun/releases/download/bun-v${opencodeBunVersion}/bun-linux-x64.zip";
          hash = "sha256-lR7iruhV8IWVruxiJSJqKY0/6oOj3NZGXAnLzN9+hI8=";
        };
      };
      opencodeBun = final.unstable.bun.overrideAttrs (oldBun: {
        version = opencodeBunVersion;
        src =
          opencodeBunSources.${final.stdenv.hostPlatform.system}
            or (throw "Unsupported Bun/OpenCode system: ${final.stdenv.hostPlatform.system}");
        passthru = (oldBun.passthru or { }) // {
          sources = opencodeBunSources;
        };
      });
      # Apple's codesign is available at a stable absolute path on Darwin but
      # is not included in Nix's build sandbox PATH. OpenCode invokes it by
      # name after embedding the bundle, so expose that host tool explicitly.
      opencodeCodesign = final.writeShellScriptBin "codesign" ''
        exec /usr/bin/codesign "$@"
      '';
      replaceBun =
        input:
        if (input.pname or null) == "bun" then
          (if final.stdenv.hostPlatform.isDarwin then opencodeBun else final.unstable.bun)
        else
          input;
    in
    opencode.packages.${final.stdenv.hostPlatform.system}.opencode.overrideAttrs (old: {
      version = "2.4.3";
      __intentionallyOverridingVersion = true;

      nativeBuildInputs = (map replaceBun (old.nativeBuildInputs or [ ])) ++ [ opencodeCodesign ];

      # v2.4.3's committed nix/hashes.json entries are stale: Bun resolves the
      # same bun.lock to a different node_modules tree than the recorded hash,
      # so the upstream FOD fails its hash check (`node_modules.nix` installs
      # per-host/CPU, hence one hash per system). Keep the fetched tree but pin
      # the hash the build actually produces (reproducible across consecutive
      # builds). Drop an entry once upstream refreshes that hashes.json key.
      node_modules =
        let
          nodeModulesHashes = {
            "aarch64-linux" = "sha256-+LjhxY054MMEG3lmkCk6riPk+x/uGV+j0ZOGEBj9KIQ=";
            "aarch64-darwin" = "sha256-a+wFH4GWGfZ5Cf41dgDfXUevze4j5KrLWBWDBWdPkpU=";
          };
          nodeModulesHash = nodeModulesHashes.${final.stdenv.hostPlatform.system} or null;
        in
        old.node_modules.overrideAttrs (
          _oldNodeModules:
          final.lib.optionalAttrs (nodeModulesHash != null) {
            outputHash = nodeModulesHash;
          }
        );

      # Turn timestamp rendering. Operators need a host rebuild plus a fresh
      # OpenCode process before this behavior appears; already-running
      # processes keep the old package.
      # v2.4.3 implements the former Git root-detection early-exit patch
      # upstream: FSUtil.up now accepts mode: "first" and Git.repo.discover
      # passes it, so the walk stops at the first .git without a local patch.
      patches = (old.patches or [ ]) ++ [
        ./opencode-turn-timestamps.patch
      ];

      # Caveman-lite compressions of the bundled model-specific system prompts
      # (anthropic / gpt / trinity). v2.4.3 keeps those three of the older
      # prompt set (beast / codex / default / gemini / kimi no longer exist),
      # and replaces each .txt file Bun bundles in at build time via the imports
      # in packages/core/src/plugin/optimize.ts. Source baseline, compression
      # style, refresh procedure, and verification steps documented in
      # ./opencode-prompts/README.md. If upstream renames any of these files,
      # the `cp -f` below will fail loud at build time — that is the canary.
      postPatch = (old.postPatch or "") + ''
        cp -f ${./opencode-prompts/anthropic.txt} packages/core/src/plugin/system-prompt/anthropic.txt
        cp -f ${./opencode-prompts/gpt.txt}       packages/core/src/plugin/system-prompt/gpt.txt
        cp -f ${./opencode-prompts/trinity.txt}   packages/core/src/plugin/system-prompt/trinity.txt
      '';
    });
}
