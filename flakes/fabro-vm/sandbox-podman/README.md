# sandbox-podman reference image

The Fabro area flake exports two `aarch64-linux` artifacts:

```sh
nix build path:flakes/fabro-vm#packages.aarch64-linux.sandbox-podman
nix build path:flakes/fabro-vm#packages.aarch64-linux.sandbox-podman-image
```

`sandbox-podman-image` is self-contained: one OCI layer carries the fixed
helper, Python 3, and `bash`, so it starts with no host `/nix/store` mount,
registry, or network. Its output contains `image.tar`, `digest`
(`sha256:<64 hex>`), `manifest.json`, `index.json`, `reference`, and `preload`.
`result/preload` loads the archive and proves
`localhost/sandbox-podman-reference@<digest>` resolves without a registry.

```sh
podman run --rm -i --network none --read-only \
  localhost/sandbox-podman-reference@$(cat result/digest) < /dev/null
```

The fixed entry point is `/bin/sandbox-helper keeper` as UID/GID `65534:65534`.
It reads 12-byte-header frames from stdin (magic `SPF1`, version, kind, stream,
reserved flags, big-endian `u32` length) and exits cleanly at EOF. Limits are
2 MiB per control frame, 64 KiB per data chunk, 1 MiB of exec stdin, 4 MiB per
workspace transfer, and 1–20,000 ms per exec timeout. Request categories are
keeper control (`ping`, `shutdown`), `exec`, and the ten `file` operations.
This protocol stage answers keeper control and returns a typed
`unsupported_operation` for exec and file frames; later helper tasks add the
handlers behind the same envelope.
