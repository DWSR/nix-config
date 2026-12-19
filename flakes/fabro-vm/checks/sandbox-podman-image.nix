# Offline verification of the reference sandbox image (spec iii-podman-sandbox,
# task 1.2; design "Policy and Podman driver", "Helper and workspace", and
# "Testing Strategy → Delivery").
#
# The check builds the area's `aarch64-linux` image artifacts, unpacks the
# archive, and proves without a container runtime that: the manifest identity
# the operator preloads resolves to the archive's configuration digest, the
# image declares the fixed keeper entry point, fixed non-root identity, and no
# host mount points, the layers carry the helper and both reference
# interpreters, and the helper copy inside the image serves a framed keeper
# probe in an empty environment. Starting that container under real rootless
# Podman is the disposable fixture's job (task 1.3), not this check's.
{
  nixpkgs,
}:
let
  # The area's package/image derivations only depend on stock nixpkgs: the
  # area overlays add `pkgs.unstable` and the iii packages, so this import
  # builds the same store paths the flake exports.
  linuxPkgs = import nixpkgs {
    system = "aarch64-linux";
  };

  sandboxPodman = linuxPkgs.callPackage ../sandbox-podman/package.nix { };
  image = linuxPkgs.callPackage ../sandbox-podman/image.nix { inherit sandboxPodman; };
in
linuxPkgs.runCommand "sandbox-podman-image-check"
  {
    nativeBuildInputs = [
      linuxPkgs.coreutils
      linuxPkgs.jq
      linuxPkgs.python3
      # Puts the helper's runtime closure in the build environment so the copy
      # extracted from the image can be executed.
      sandboxPodman
    ];
  }
  ''
    set -euo pipefail

    documented="$(cat ${image.digest})"

    mkdir image
    tar -xf ${image.archive} -C image

    config_path="$(jq -r '.[0].Config' image/manifest.json)"
    test -f "image/$config_path"

    # Fixed entry point, fixed non-root identity, and no image-declared host
    # mount points that a preload would carry into the container.
    jq -e '.config.Cmd == ["/bin/sandbox-helper", "keeper"]' "image/$config_path" > /dev/null
    jq -e '.config.User == "1000:1000"' "image/$config_path" > /dev/null
    jq -e '.config.WorkingDir == "/"' "image/$config_path" > /dev/null
    jq -e '.config.Env | index("PATH=/bin") != null' "image/$config_path" > /dev/null
    jq -e '(.config.Volumes // {}) == {}' "image/$config_path" > /dev/null

    # The documented preload digest is the archive's configuration digest.
    recomputed="sha256:$(sha256sum "image/$config_path" | cut -d' ' -f1)"
    if [ "$documented" != "$recomputed" ]; then
      echo "documented digest '$documented' does not match the archive config digest '$recomputed'" >&2
      exit 1
    fi

    # The image root carries the helper and both catalog interpreters, each
    # resolved through a store path baked into the layer rather than a host
    # mount. The layers are read as data: `/nix/store` is a read-only
    # directory in the archive, so the members are listed instead of
    # materialized as a filesystem.
    : > listing
    for layer in $(jq -r '.[0].Layers[]' image/manifest.json); do
      tar -tf "image/$layer" >> listing
    done

    for entry in bin/sandbox-helper bin/bash bin/sh bin/python3; do
      grep -Eq "^(\./)?$entry$" listing || {
        echo "image has no /$entry" >&2
        exit 1
      }
    done
    for store_path in 'sandbox-podman' 'bash-' 'python3-'; do
      grep -q "nix/store/[a-z0-9]*-$store_path" listing || {
        echo "image has no store closure for $store_path" >&2
        exit 1
      }
    done

    # Run the keeper from the image's own copy, in an empty environment: no
    # host mount, PATH, or inherited variable is needed to start it. The bytes
    # come out of the layer; running them proves the fixed entry point serves
    # the framed protocol with its image-provided closure.
    helper_member="$(grep -E 'nix/store/[^/]+-sandbox-podman-[^/]+/bin/sandbox-helper$' listing | head -1)"
    test -n "$helper_member"
    layer="$(jq -r '.[0].Layers[0]' image/manifest.json)"
    tar -xOf "image/$layer" "$helper_member" > helper
    chmod 755 helper
    python3 - > probe.bin <<'PY'
    import struct
    import sys

    payload = b'{"Keeper":"Probe"}'
    sys.stdout.buffer.write(bytes([1]) + struct.pack(">I", len(payload)) + payload)
    PY

    env -i "$PWD/helper" keeper < probe.bin > reply.bin

    python3 - reply.bin <<'PY'
    import json
    import struct
    import sys

    raw = open(sys.argv[1], "rb").read()
    assert raw[:1] == b"\x01", raw[:1]
    length = struct.unpack(">I", raw[1:5])[0]
    assert len(raw) == 5 + length, len(raw)
    assert json.loads(raw[5:]) == {"Keeper": {"protocol": 1}}, raw[5:]
    PY

    touch $out
  ''
