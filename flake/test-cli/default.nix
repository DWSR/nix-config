# Root-owned Rust CLI (`nix-config`) replacing the Python CI tooling scripts.
# `package` builds the binary and runs the crate's offline tests; `liveTests`
# compiles test binaries from the crate alone (cacheable across repository
# changes), then executes them against the checked-out repository.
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
  # Compile every test target without the repository as an input. A repo
  # change then only re-runs the already-built binaries instead of rebuilding
  # this crate from scratch on every CI run.
  testBinaries = pkgs.rustPlatform.buildRustPackage (
    base
    // {
      pname = "nix-config-test-binaries";
      src = pkgs.lib.cleanSource ./.;
      doCheck = false;
      nativeBuildInputs = [
        pkgs.bash
        pkgs.coreutils
        pkgs.git
        pkgs.python3
      ];
      buildPhase = ''
        runHook preBuild
        cargo test --no-run --offline --jobs "$NIX_BUILD_CORES" \
          --profile release --message-format=json > "$TMPDIR/test-artifacts.json"
        runHook postBuild
      '';
      installPhase = ''
        runHook preInstall
        mkdir -p "$out/bin"
        python3 - "$TMPDIR/test-artifacts.json" "$out/bin" <<'PY'
        import json
        import os
        import shutil
        import sys

        source, destination = sys.argv[1], sys.argv[2]
        seen = {}
        count = 0
        with open(source, encoding="utf-8") as handle:
            for line in handle:
                try:
                    message = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if message.get("reason") != "compiler-artifact":
                    continue
                if not (message.get("profile") or {}).get("test"):
                    continue
                executable = message.get("executable")
                if not executable or not os.path.isfile(executable):
                    continue
                target = (message.get("target") or {}).get("name") or f"test{count}"
                safe = "".join(ch if ch.isalnum() or ch in "-_" else "_" for ch in target)
                index = seen.get(safe, 0)
                seen[safe] = index + 1
                name = f"{index}-{safe}" if index else safe
                shutil.copy2(executable, os.path.join(destination, name))
                os.chmod(os.path.join(destination, name), 0o755)
                count += 1
        if count == 0:
            raise SystemExit("no Rust test executables were produced")
        PY
        runHook postInstall
      '';
    }
  );
in
{
  inherit package;

  liveTests =
    pkgs.runCommand "nix-config-live-tests-0.1.0"
      {
        nativeBuildInputs = [
          pkgs.bash
          pkgs.coreutils
          pkgs.git
          pkgs.python3
        ];
      }
      ''
        export HOME=$(mktemp -d)
        cp -R ${../../.} repo
        chmod -R u+w repo
        export NIX_CONFIG_REPO="$PWD/repo"
        export NIX_CONFIG_MANIFEST_DIR="$PWD/repo/flake/test-cli"
        export NIX_CONFIG_BIN=${package}/bin/nix-config
        for test_bin in ${testBinaries}/bin/*; do
          echo "running $(basename "$test_bin")"
          "$test_bin"
        done
        touch "$out"
      '';
}
