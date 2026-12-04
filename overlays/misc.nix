# Miscellaneous package overrides and custom packages
{ inputs }:
final: prev: {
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

  python312 = prev.python312.override {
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
    };
  };

  kagimcp = final.python312Packages.buildPythonApplication {
    pname = "kagimcp";
    version = "0.1.4";
    format = "wheel";

    src = final.python312Packages.fetchPypi {
      pname = "kagimcp";
      version = "0.1.4";
      format = "wheel";
      dist = "py3";
      python = "py3";
      abi = "none";
      platform = "any";
      hash = "sha256-gJhxPOKy9i+wpjsvCvWwytSkDdKb1jD8z4DvjQHq8Hs=";
    };

    dependencies = with final.python312Packages; [
      kagiapi
      mcp
      pydantic
    ];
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
