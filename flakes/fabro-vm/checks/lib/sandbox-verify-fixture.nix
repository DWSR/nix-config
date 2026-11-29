# Self-contained `fabro-sandbox-verify` binary for the offline verify suite.
# The live host tools are faked while the archive, digest, tar, and JSON
# handling stay real, so the loader fixture and the root real-guest check
# exercise the same subcommand contract without podman, the Fabro API, or a
# switched guest.
{ pkgs }:
let
  inherit (pkgs) lib;

  imageName = "localhost/fabro-sandbox";
  matchingDigest = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

  fakeNix = pkgs.writeShellApplication {
    name = "nix-store";
    text = ''
      case "''${1:-}" in
        --query)
          printf '%s\n' "/nix/store/fake-sandbox-archive.drv"
          ;;
        --realise)
          for arg in "$@"; do
            if [ "$arg" = "--check" ]; then
              exit "''${FABRO_VERIFY_FAKE_CHECK_EXIT:-0}"
            fi
          done
          exit 0
          ;;
      esac
      exit 0
    '';
  };

  fakeCurl = pkgs.writeShellApplication {
    name = "curl";
    text = ''
      out=""
      while [ "$#" -gt 0 ]; do
        case "$1" in
          -o) out="$2"; shift 2 ;;
          -w) shift 2 ;;
          -H) shift 2 ;;
          *) shift ;;
        esac
      done
      if [ -n "''${FABRO_VERIFY_FAKE_CURL_BODY:-}" ] && [ -n "$out" ]; then
        cp "''${FABRO_VERIFY_FAKE_CURL_BODY}" "$out"
      fi
      printf '%s' "''${FABRO_VERIFY_FAKE_CURL_STATUS:-200}"
      exit "''${FABRO_VERIFY_FAKE_CURL_EXIT:-0}"
    '';
  };

  fakeSmoke = pkgs.writeShellApplication {
    name = "fabro-sandbox-smoke";
    text = ''
      exit 0
    '';
  };

  # A real single-entry OCI index tar so the script's tar -xOf / jq digest
  # extraction runs for real.
  fakeArchive =
    pkgs.runCommand "fake-sandbox-archive.tar"
      {
        nativeBuildInputs = [ pkgs.gnutar ];
      }
      ''
        mkdir -p tree
        printf '%s' '{"schemaVersion":2,"manifests":[{"digest":"${matchingDigest}"}]}' > tree/index.json
        ( cd tree && tar -cf "$out" index.json )
      '';

  fakeDigest = pkgs.writeText "fake-sandbox-digest" matchingDigest;
in
pkgs.callPackage ../../scripts/fabro-sandbox-verify.nix {
  name = imageName;
  archive = fakeArchive;
  digest = fakeDigest;
  nix = fakeNix;
  curl = fakeCurl;
  smoke = fakeSmoke;
  inherit lib;
}
