# Exposes the pinned nixpkgs-unstable re-exports as `pkgs.unstable` for the
# repository's stable package set, with the gh-stack and graphite-cli fixes
# that consumers already depend on.
{ inputs }:
final: _prev: {
  unstable = import inputs.nixpkgs-unstable {
    inherit (final.stdenv.hostPlatform) system;
    config.allowUnfree = true;
    overlays = [
      (_ufinal: uprev: {
        gh-stack = uprev.gh-stack.overrideAttrs (_: rec {
          version = "0.1.1";
          src = uprev.fetchFromGitHub {
            owner = "github";
            repo = "gh-stack";
            tag = "v${version}";
            hash = "sha256-jwfqiCnCOOW0AKA52hbgvCCoLzfFX+QfM+vXABkzZgw=";
          };
          vendorHash = "sha256-0Xtr/MOpX4u5GnbRdNxKPA0GpSzi8PIbVc9MmP05De4=";
        });
      })

      # nixpkgs-unstable's graphite-cli 1.8.6 fails to build on
      # aarch64-darwin, and because it is `unfree` Hydra never caches it, so
      # the failure only surfaces on a local build. Two upstream bugs:
      #   1. postInstall generates shell completions by running
      #      `gt completion`/`gt fish`, but the vercel/pkg `gt` binary exits
      #      non-zero with empty output when run offline (HOME=/homeless-shelter)
      #      in the Nix sandbox, so installShellCompletion aborts on the
      #      resulting zero-size file.
      #   2. the Darwin fixupPhase runs `strip`, which shifts the vercel/pkg
      #      virtual-filesystem byte offsets and corrupts the binary
      #      ("Pkg: Error reading from file."); upstream only sets `dontFixup`
      #      on Linux (dontFixup = isLinux).
      # gt-mcp only needs `gt` on PATH, so drop the completions and skip fixup.
      (_ufinal: uprev: {
        graphite-cli = uprev.graphite-cli.overrideAttrs (_: {
          dontFixup = true;
          postInstall = "";
        });
      })

      # nixpkgs-unstable's openai 3.14.1 leaves a `Stream._iter_events` async
      # generator to be closed by GC; on Python 3.14 that close raises out of
      # the collector, and pytest's unraisable-exception hook fails whichever
      # test happens to be running (`test_async_redirect_origin` in the
      # observed build). The warning is timing-dependent and not tied to that
      # test, so disable the check for this dependency on the unstable pin.
      (_ufinal: uprev: {
        pythonPackagesExtensions = (uprev.pythonPackagesExtensions or [ ]) ++ [
          (_pyfinal: pyprev: {
            openai = pyprev.openai.overridePythonAttrs (_: {
              doCheck = false;
            });
          })
        ];
      })
    ];
  };
}
