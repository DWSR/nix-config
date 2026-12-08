{
  bash,
  bashInteractive,
  buildEnv,
  coreutils,
  dockerTools,
  gnutar,
  jq,
  podman,
  python3,
  runCommand,
  sandbox-podman,
}:
let
  name = "sandbox-podman-reference";
  tag = "1.2";
  ref = "localhost/${name}";

  root = buildEnv {
    name = "${name}-root";
    paths = [
      sandbox-podman
      bashInteractive
      python3
      coreutils
    ];
    pathsToLink = [ "/bin" ];
  };

  dockerImage = dockerTools.buildImage {
    inherit name tag;
    compressor = "none";
    copyToRoot = root;
    extraCommands = ''
      mkdir -p workspace tmp
      chmod 1777 tmp
    '';
    config = {
      Entrypoint = [
        "/bin/sandbox-helper"
        "keeper"
      ];
      WorkingDir = "/workspace";
      Env = [
        "PATH=/bin"
        "HOME=/tmp"
      ];
      User = "65534:65534";
    };
  };
in
runCommand "${name}-image"
  {
    nativeBuildInputs = [
      coreutils
      gnutar
      jq
    ];
  }
  ''
    set -euo pipefail

    src="$TMPDIR/docker"
    oci="$TMPDIR/oci"
    layers="$TMPDIR/layers.txt"
    mkdir -p "$src" "$oci/blobs/sha256" "$out"
    tar -xf ${dockerImage} -C "$src"

    config_file="$src/$(jq -r '.[0].Config' "$src/manifest.json")"
    jq -e '.config.Entrypoint == ["/bin/sandbox-helper", "keeper"]' "$config_file" >/dev/null
    if jq -e '(.config.Volumes // {}) | length > 0' "$config_file" >/dev/null; then
      echo "sandbox-podman-image: the reference image must not declare volumes" >&2
      exit 1
    fi

    : > "$layers"
    while IFS= read -r layer; do tar -tf "$src/$layer" >> "$layers"; done \
      < <(jq -r '.[0].Layers[]' "$src/manifest.json")
    for required in ./bin/sandbox-helper ./bin/python3 ./bin/bash ./workspace/ ./tmp/; do
      grep -qxF "$required" "$layers" || {
        echo "sandbox-podman-image: image layer is missing $required" >&2
        exit 1
      }
    done

    config_digest="$(sha256sum "$config_file" | cut -d' ' -f1)"
    config_size="$(wc -c < "$config_file" | tr -d ' ')"
    cp "$config_file" "$oci/blobs/sha256/$config_digest"

    layer_entries='[]'
    while IFS= read -r layer; do
      digest="$(sha256sum "$src/$layer" | cut -d' ' -f1)"
      size="$(wc -c < "$src/$layer" | tr -d ' ')"
      cp "$src/$layer" "$oci/blobs/sha256/$digest"
      layer_entries="$(
        jq -c --arg digest "sha256:$digest" --argjson size "$size" \
          '. + [{ mediaType: "application/vnd.oci.image.layer.v1.tar", digest: $digest, size: $size }]' \
          <<< "$layer_entries"
      )"
    done < <(jq -r '.[0].Layers[]' "$src/manifest.json")

    jq -n --arg config "sha256:$config_digest" --argjson size "$config_size" \
      --argjson layers "$layer_entries" \
      '{ schemaVersion: 2, mediaType: "application/vnd.oci.image.manifest.v1+json",
         config: { mediaType: "application/vnd.oci.image.config.v1+json", digest: $config, size: $size },
         layers: $layers }' > "$oci/manifest.json"

    manifest_digest="$(sha256sum "$oci/manifest.json" | cut -d' ' -f1)"
    manifest_size="$(wc -c < "$oci/manifest.json" | tr -d ' ')"
    cp "$oci/manifest.json" "$oci/blobs/sha256/$manifest_digest"

    jq -n --arg digest "sha256:$manifest_digest" --argjson size "$manifest_size" \
      --arg ref "${ref}:${tag}" \
      '{ schemaVersion: 2, mediaType: "application/vnd.oci.image.index.v1+json",
         manifests: [{ mediaType: "application/vnd.oci.image.manifest.v1+json",
           digest: $digest, size: $size,
           annotations: { "org.opencontainers.image.ref.name": $ref } }] }' > "$oci/index.json"
    printf '{"imageLayoutVersion":"1.0.0"}\n' > "$oci/oci-layout"

    tar -C "$oci" --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
      -cf "$out/image.tar" .

    digest="sha256:$manifest_digest"
    if ! printf '%s' "$digest" | grep -Eqx 'sha256:[0-9a-f]{64}'; then
      echo "sandbox-podman-image: malformed manifest digest: $digest" >&2
      exit 1
    fi
    printf '%s\n' "$digest" > "$out/digest"
    printf '%s@%s\n' "${ref}" "$digest" > "$out/reference"
    cp "$oci/manifest.json" "$out/manifest.json"
    cp "$oci/index.json" "$out/index.json"
    cp "$oci/oci-layout" "$out/oci-layout"

    cat > "$out/preload" <<'PRELOAD'
    #!@bash@
    set -euo pipefail
    archive="''${SANDBOX_PODMAN_IMAGE_ARCHIVE:-@out@/image.tar}"
    digest_file="''${SANDBOX_PODMAN_IMAGE_DIGEST:-@out@/digest}"
    reference_file="''${SANDBOX_PODMAN_IMAGE_REFERENCE:-@out@/reference}"
    podman="''${SANDBOX_PODMAN_PODMAN:-@podman@}"
    for path in "$archive" "$digest_file" "$reference_file"; do
      [ -f "$path" ] || { echo "sandbox-podman-image-preload: missing $path" >&2; exit 1; }
    done
    digest="$(< "$digest_file")"
    reference="$(< "$reference_file")"
    [[ "$digest" =~ ^sha256:[0-9a-f]{64}$ ]] || {
      echo "sandbox-podman-image-preload: invalid digest: $digest" >&2
      exit 1
    }
    "$podman" load -i "$archive"
    "$podman" image exists "$reference" || {
      echo "sandbox-podman-image-preload: digest does not resolve: $reference" >&2
      exit 1
    }
    printf '%s\n' "$reference"
    PRELOAD
    substituteInPlace "$out/preload" \
      --replace-fail '@bash@' '${bash}/bin/bash' \
      --replace-fail '@podman@' '${podman}/bin/podman' \
      --replace-fail '@out@' '${placeholder "out"}'
    chmod 0755 "$out/preload"
  ''
