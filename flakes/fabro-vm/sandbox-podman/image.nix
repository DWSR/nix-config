# Offline reference image for the private Podman sandbox (spec
# iii-podman-sandbox, task 1.2; design "Policy and Podman driver" and "Helper
# and workspace").
#
# The image is self-contained: the fixed `sandbox-helper` keeper entry point,
# Python, and a POSIX shell are copied into the image root together with their
# Nix store closure, so a sandbox needs no host mount, no registry access, and
# no network. The worker binary shares the package but is unreachable from the
# fixed entry point, which the driver overrides anyway.
#
# `archive` is a loadable Docker/OCI archive for `podman load`. `digest` is the
# content digest of the image configuration, which is both the manifest
# identity of this image and the image ID Podman reports for it. The operator's
# preload step resolves that documented digest:
#
#   podman load -i "$(nix build --print-out-paths \
#     'path:.#packages.aarch64-linux.sandbox-podman-image')"
#   podman image inspect --format '{{.Id}}' localhost/sandbox-podman
#
# The driver launches the verified local image ID with pull disabled.
{
  pkgs,
  sandboxPodman,
}:
let
  # `pathsToLink = [ "/bin" ]` keeps the image root to a single command
  # directory: the helper, `bash` (and its `sh`), and `python3` are reachable
  # on the image's only PATH entry.
  root = pkgs.buildEnv {
    name = "sandbox-podman-image-root";
    paths = [
      sandboxPodman
      pkgs.bash
      pkgs.python3
    ];
    pathsToLink = [ "/bin" ];
  };

  archive = pkgs.dockerTools.buildImage {
    name = "localhost/sandbox-podman";
    tag = "latest";
    copyToRoot = root;
    config = {
      # The container's fixed entry point is the keeper, never an image or
      # caller-supplied command.
      Cmd = [
        "/bin/sandbox-helper"
        "keeper"
      ];
      WorkingDir = "/";
      # The workload identity is the fixed non-root user the driver also
      # provisions the `/workspace` and `/tmp` tmpfs mounts for. The image
      # cannot be started as root by accident.
      User = "1000:1000";
      Env = [
        "PATH=/bin"
        "HOME=/tmp"
        "TMPDIR=/tmp"
        # Interpreter caches would target the read-only image root.
        "PYTHONDONTWRITEBYTECODE=1"
      ];
    };
  };

  # OCI/Docker archives name the configuration blob by its content digest. The
  # digest derivation recomputes that content digest instead of trusting the
  # file name, so the documented identity cannot drift from the archive.
  digest =
    pkgs.runCommand "sandbox-podman-image-digest"
      {
        nativeBuildInputs = [
          pkgs.jq
          pkgs.coreutils
        ];
      }
      ''
        set -euo pipefail

        config_path="$(tar -xOf ${archive} manifest.json | jq -r '.[0].Config')"
        content_digest="$(tar -xOf ${archive} "$config_path" | sha256sum | cut -d' ' -f1)"

        if [ "$content_digest" != "$(basename "$config_path" .json)" ]; then
          echo "sandbox-podman-image-digest: manifest config '$config_path' does not match its content digest '$content_digest'" >&2
          exit 1
        fi
        if ! printf 'sha256:%s' "$content_digest" | grep -Eqx 'sha256:[0-9a-f]{64}'; then
          echo "sandbox-podman-image-digest: '$content_digest' is not a sha256 content digest" >&2
          exit 1
        fi

        printf 'sha256:%s\n' "$content_digest" > "$out"
      '';
in
{
  inherit archive digest;
}
