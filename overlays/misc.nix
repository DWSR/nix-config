# Miscellaneous package overrides and custom packages
{ inputs }:
final: _prev: {
  git-issue-tracker = final.stdenv.mkDerivation {
    pname = "git-issue-tracker";
    version = inputs.git-issue-tracker.shortRev or "unknown";
    src = inputs.git-issue-tracker;
    dontBuild = true;
    installPhase = ''
      mkdir -p $out/bin
      cp -r bin/. $out/bin/
      chmod +x $out/bin/*
    '';
  };

  imagesnap = final.stdenvNoCC.mkDerivation rec {
    pname = "imagesnap";
    version = "0.3.0";

    src = final.fetchurl {
      url = "https://github.com/rharder/imagesnap/releases/download/v${version}/imagesnap-v${version}";
      hash = "sha256-LAFTG2b+QbYygr8lURfi4dOQ0Daq07vax/v0bMzJ82g=";
    };

    dontUnpack = true;
    dontConfigure = true;
    dontBuild = true;
    # Preserve upstream's universal binary, ad-hoc signature, and camera
    # entitlement. The binary links only macOS system frameworks and runtimes.
    dontFixup = true;

    installPhase = ''
      runHook preInstall

      install -Dm755 "$src" "$out/bin/imagesnap"

      runHook postInstall
    '';

    meta = {
      description = "Command-line tool for capturing images from video devices";
      homepage = "https://github.com/rharder/imagesnap";
      license = final.lib.licenses.publicDomain;
      mainProgram = "imagesnap";
      platforms = final.lib.platforms.darwin;
    };
  };

  kagimcp =
    let
      # kagimcp 0.1.x targets the mcp 1.x SDK, whose FastMCP API mcp 2.x
      # removed. Keep the app on a scoped Python set pinned to mcp 1.26
      # instead of downgrading mcp for every python312 consumer.
      python = final.python312.override {
        packageOverrides = pyFinal: _pyPrev: {
          kagiapi = pyFinal.buildPythonPackage rec {
            pname = "kagiapi";
            version = "0.2.1";
            format = "wheel";

            src = pyFinal.fetchPypi {
              inherit pname version format;
              dist = "py3";
              python = "py3";
              abi = "none";
              platform = "any";
              hash = "sha256-8/FGaQgEHRF3cLf5O+4SCX4RTdUYxN2jVBPfeFVGeZo=";
            };
            dependencies = with pyFinal; [
              requests
              typing-extensions
            ];
          };

          mcp = pyFinal.buildPythonPackage {
            pname = "mcp";
            version = "1.26.0";
            format = "wheel";

            src = pyFinal.fetchPypi {
              pname = "mcp";
              version = "1.26.0";
              format = "wheel";
              dist = "py3";
              python = "py3";
              abi = "none";
              platform = "any";
              hash = "sha256-kEohwzwlqpjdvrRycwM8Q15ZW7rP2xd/S9h/bc7r4co=";
            };

            dependencies =
              with pyFinal;
              [
                anyio
                httpx
                httpx-sse
                jsonschema
                pydantic
                pydantic-settings
                pyjwt
                python-multipart
                sse-starlette
                starlette
                typing-extensions
                typing-inspection
                uvicorn
              ]
              ++ pyjwt.optional-dependencies.crypto;

            optional-dependencies = {
              cli = with pyFinal; [
                python-dotenv
                typer
              ];
            };
          };
        };
      };
    in
    python.pkgs.buildPythonApplication {
      pname = "kagimcp";
      version = "0.1.5";
      format = "wheel";

      src = python.pkgs.fetchPypi {
        pname = "kagimcp";
        version = "0.1.5";
        format = "wheel";
        dist = "py3";
        python = "py3";
        abi = "none";
        platform = "any";
        hash = "sha256-uIglxAY5CwW0QwSPUCLQXFjFeFtcya39dS3sE5FB43Q=";
      };

      # Upstream pins pydantic~=2.12.5 while nixpkgs ships 2.13.x; the
      # import check below still exercises the installed runtime.
      dontCheckRuntimeDeps = true;

      dependencies = with python.pkgs; [
        kagiapi
        mcp
        pydantic
      ];

      # kagimcp instantiates KagiClient at import time and requires a key.
      env.KAGI_API_KEY = "import-check";

      pythonImportsCheck = [ "kagimcp" ];
    };

  tsidp = final.buildGoModule rec {
    pname = "tsidp";
    version = "unstable-2026-12-22";

    src = final.fetchFromGitHub {
      owner = "tailscale";
      repo = "tsidp";
      rev = "a2a5cff0b782dc90dca3de801212dc0816854b70";
      hash = "sha256-L+Z9FvmGuGDVXjweFIFJYl+DliMtTgcJHlaXKH1iGEE=";
    };

    vendorHash = "sha256-zVbKqK9XnUi1pNitw9QkKEmxtr0wgPKCtrVgjoKvNlU=";
    patches = [ ./tsidp-oidc.patch ];
    subPackages = [ "." ];
    env.CGO_ENABLED = 0;
    ldflags = [
      "-s"
      "-w"
    ];

    meta = {
      description = "Tailscale OpenID Connect Identity Provider";
      homepage = "https://github.com/tailscale/tsidp";
      license = final.lib.licenses.bsd3;
      mainProgram = "tsidp";
      platforms = final.lib.platforms.linux;
    };
  };

  tailscale_exporter = final.buildGoModule rec {
    pname = "tailscale_exporter";
    version = "1.4.2";

    src = final.fetchFromGitHub {
      owner = "josh";
      repo = "tailscale_exporter";
      tag = "v${version}";
      hash = "sha256-KxQM1GzNkCrgQA/xcROWiBscFhEjpvwZFyCl1FpU4qA=";
    };

    vendorHash = "sha256-T2gIf8LjxJVZGZ9LGUuIDcZ2ltbVPWnmVrdDSKsgM2I=";

    # Authenticate with Tailscale workload identity federation using a
    # Fly-issued OIDC ID token supplied by fly-oidc-wrapper.
    patches = [ ./tailscale-exporter-oidc.patch ];

    env.CGO_ENABLED = 0;
    ldflags = [
      "-s"
      "-w"
      "-X main.Version=${version}"
    ];

    postInstall = final.lib.optionalString final.stdenv.hostPlatform.isLinux ''
      substituteInPlace ./systemd/*.service --replace-fail /usr/bin/tailscale_exporter $out/bin/tailscale_exporter
      install -D --mode=0444 --target-directory $out/lib/systemd/system ./systemd/*
    '';

    meta = {
      description = "Prometheus exporter for Tailscale device metrics";
      homepage = "https://github.com/josh/tailscale_exporter";
      license = final.lib.licenses.mit;
      mainProgram = "tailscale_exporter";
      platforms = final.lib.platforms.unix;
    };
  };

  tailscalesd = final.buildGoModule rec {
    pname = "tailscalesd";
    version = "0.5.0";

    src = final.fetchFromGitHub {
      owner = "cfunkhouser";
      repo = "tailscalesd";
      tag = "v${version}";
      hash = "sha256-FaM2kr3fBC1R2Kgvf5xz4zAw8JQGOmN3fQhHayB/Zs0=";
    };

    vendorHash = "sha256-/nmX0Zqwda5LRC9cmLneU1NJa/VL8vgG284BtjiNTbE=";

    subPackages = [ "cmd/tailscalesd" ];

    # Authenticate with Tailscale workload identity federation using a
    # Fly-issued OIDC ID token supplied by fly-oidc-wrapper.
    patches = [ ./tailscalesd-oidc.patch ];

    env = {
      CGO_ENABLED = 0;
      # Go 1.27 enables jsonv2 by default, but this pinned
      # go-json-experiment/json release aliases an older standard-library
      # API; build the module's own implementation instead.
      GOEXPERIMENT = "nojsonv2";
    };
    ldflags = [
      "-s"
      "-w"
      "-X main.Version=${version}"
    ];

    meta = {
      description = "Prometheus Service Discovery for Tailscale";
      homepage = "https://github.com/cfunkhouser/tailscalesd";
      license = final.lib.licenses.mit;
      mainProgram = "tailscalesd";
      platforms = final.lib.platforms.unix;
    };
  };

  tokscale = final.rustPlatform.buildRustPackage rec {
    pname = "tokscale";
    version = "4.24.0";

    src = final.fetchFromGitHub {
      owner = "junhoyeo";
      repo = "tokscale";
      tag = "v${version}";
      hash = "sha256-7OsuFS1QZI1kk7wM88dMJMCPsq7oP689IWHw9jh/GC8=";
    };

    cargoHash = "sha256-NLJabMhve2L7vX4bYFmZci9Z1hSTf1+em+eEXCEV6BQ=";

    # Only build the CLI binary from the Cargo workspace.
    cargoBuildFlags = [
      "-p"
      "tokscale-cli"
    ];

    nativeBuildInputs = [ final.pkg-config ];
    buildInputs = [
      final.sqlite
      final.zstd
    ];

    # Upstream tests exercise the user's real session data and network
    # (leaderboard, pricing lookups). Skip in Nix builds.
    doCheck = false;

    meta = {
      description = "CLI and TUI for tracking AI coding assistant token usage and costs";
      homepage = "https://github.com/junhoyeo/tokscale";
      license = final.lib.licenses.mit;
      mainProgram = "tokscale";
      platforms = final.lib.platforms.unix;
    };
  };

}
