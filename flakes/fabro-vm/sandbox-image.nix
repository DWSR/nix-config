# The repo-owned sandbox image for the fabro-vm guest's `default` Fabro
# environment (spec `nix-built-container-for-default-fabro-environmen`).
#
# `fabro.sandboxImage.archive` is the OCI archive built with the pinned
# `nix-snapshotter` input (root's guest package set applies its overlay to
# supply `pkgs.nix-snapshotter`; the area fixture supplies a neutral stand-in
# for wiring checks). The archive is a store-path *manifest*: its layers
# hold empty `/nix/store/<path>` mountpoints plus rootfs symlinks, and the
# real content is supplied by the host `/nix/store` bind mount declared in
# ./sandbox.nix. It is `aarch64-linux` and therefore built on the guest; the
# darwin host evaluates but cannot build it, mirroring
# `packages.aarch64-linux.fabro-vm-image`.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.fabro.sandboxImage;

  # npm-installed bin shims start with `#!/usr/bin/env node`; without a
  # `/usr/bin/env` they exit 126 even when the interpreter is on PATH. The
  # image root is read-only and has no `/usr`, so provide the symlink through
  # the same `contents`/`pathsToLink` mechanism as the other packages. The
  # target `/bin/env` is coreutils' env, already linked into the image root.
  usrBinEnv = pkgs.runCommand "fabro-sandbox-usr-bin-env" { } ''
    mkdir -p $out/usr/bin
    ln -s /bin/env $out/usr/bin/env
  '';
in
{
  options.fabro.sandboxImage = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Whether the repo-owned sandbox image is the guest's Fabro
        `default` environment image source.
      '';
    };

    name = lib.mkOption {
      type = lib.types.str;
      default = "localhost/fabro-sandbox";
      description = ''
        OCI image name. Fabro references the image by
        `<name>@<digest>`; the name is also the archive derivation's
        `nix-image-<baseName>.tar` stem.
      '';
    };

    tag = lib.mkOption {
      type = lib.types.str;
      default = "latest";
      description = ''
        Local tag retained for the loaded image (storage only — Fabro
        resolves the immutable digest, not the tag).
      '';
    };

    contents = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = with pkgs; [
        bashInteractive
        git
        gh
        coreutils
        findutils
        gnugrep
        gnused
        python3
        nix
        util-linux
        cacert
        ripgrep
        gawk
        jq
        curl
        kiro-spec
        fabro
        usrBinEnv
      ];
      defaultText = lib.literalExpression ''
        with pkgs; [ bashInteractive git gh coreutils findutils gnugrep gnused python3 nix util-linux cacert ripgrep gawk jq curl kiro-spec fabro usrBinEnv ]
      '';
      description = ''
        Packages the image exposes in its root: the `/bin` command path
        (bash, git, gh, coreutils, findutils, gnugrep, sed, python3, nix,
        util-linux, ripgrep, gawk, jq, and curl) plus cacert's
        `/etc/ssl/certs` CA bundle and the `usrBinEnv` `/usr/bin/env`
        symlink. The Fabro sandbox driver runs scripts through `setsid` and
        `env`, so util-linux's `setsid` must be on the path or every command
        node exits 127 with `sandbox-driver: the container image must provide
        setsid and env`. Pebble (the agent harness Fabro runs agent nodes
        with) probes for bash, find, and grep in the execution scope before
        building a session and fails with `Scope command failed: Pebble
        requires Bash, find, and grep in the execution scope` when findutils
        or gnugrep are missing, so both must be present. The .fabro
        workflow packages (dispatch, oneshot, kiro-spec, kiro-task,
        dependabot) run their command nodes as Python scripts, so python3
        must be on the path or every such node fails with `env: 'python3':
        No such file or directory` (the upstream `buildpack-deps` image this
        replaces shipped it). Containers see neither the guest's `/etc/ssl`
        nor its CA configuration, so without the bundle https clients (git,
        gh, curl) fail TLS validation; the `SSL_CERT_FILE` entry in
        `imageConfig.Env` points at it. ripgrep, gawk, jq, and curl are for
        workflow agents that expect the usual developer tools and otherwise
        burn turns on `rg: command not found` / `awk: command not found`.
        The `kiro-spec` CLI must stay on the image's `/bin` command path:
        `/bin` is the image's only `PATH` entry, and the sandbox driver and
        workflow command nodes invoke it by name. The `fabro` CLI must also
        stay on the image's `/bin` command path: dispatched oneshot runs
        invoke `fabro preflight` during environment preflight, and a missing
        binary aborts every such run with ENOENT.
      '';
    };

    imageConfig = lib.mkOption {
      type = lib.types.attrs;
      default = {
        Env = [
          "PATH=/bin"
          "HOME=/tmp"
          "XDG_CACHE_HOME=/tmp/nix-cache"
          "NIX_REMOTE=daemon"
          "NIX_CONFIG=experimental-features = nix-command flakes"
          "SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt"
        ];
        Cmd = [ "/bin/bash" ];
        WorkingDir = "/";
      };
      description = ''
        OCI image configuration. `Env` must carry `PATH=/bin` (the Fabro
        Docker provider runs a non-login shell, so the path cannot come
        from a profile), `HOME` and `XDG_CACHE_HOME` (the container has no
        `/etc/passwd`-derived home, so without them Nix resolves its flake
        registry and fetcher/eval caches relative to the working directory:
        `nix registry list` fails with `error: not an absolute path:
        ".cache/nix/flake-registry.json"` and caches land in `/workspace`,
        dirtying the checkout or getting committed by the dependabot
        `amend` stage; both point into the writable container `/tmp` to
        match the proven workaround and keep caches out of the workspace),
        `NIX_REMOTE=daemon` (the host daemon socket bind-mounted by
        ./sandbox.nix), `NIX_CONFIG` enabling the `nix-command` and `flakes`
        experimental features (containers see neither the guest's
        /etc/nix/nix.conf nor any per-user config, so without it plain `nix`
        commands fail the experimental-features gate before ever reaching
        the daemon), and `SSL_CERT_FILE` pointing at the CA bundle linked
        into the image root from cacert. Both OpenSSL (git's libcurl, curl)
        and Go's crypto/x509 (gh) honor `SSL_CERT_FILE`, so one variable
        covers every https client in the container.
      '';
    };

    copyToRoot = lib.mkOption {
      type = lib.types.package;
      readOnly = true;
      default = pkgs.buildEnv {
        name = "fabro-sandbox-root";
        paths = cfg.contents;
        pathsToLink = [
          "/bin"
          "/etc/ssl/certs"
          "/usr/bin"
        ];
      };
      description = ''
        Read-only root filesystem derivation: the `contents` packages'
        `/bin` entries, cacert's `/etc/ssl/certs` bundle, and the
        `usrBinEnv` `/usr/bin/env` symlink linked into the image root, with
        their store-path prefix stripped and placed at the image root by
        `buildImage`.
      '';
    };

    archive = lib.mkOption {
      type = lib.types.package;
      readOnly = true;
      default = pkgs.nix-snapshotter.buildImage {
        inherit (cfg) name tag copyToRoot;
        config = cfg.imageConfig;
      };
      description = ''
        Read-only OCI archive (`nix-image-<baseName>.tar`) built with the
        pinned `nix-snapshotter`. Its layers hold empty store-path
        mountpoints; the host `/nix/store` bind mount supplies the content.
      '';
    };

    digest = lib.mkOption {
      type = lib.types.package;
      readOnly = true;
      default =
        pkgs.runCommand "fabro-sandbox-image-digest"
          {
            nativeBuildInputs = [
              pkgs.jq
              pkgs.coreutils
            ];
          }
          ''
            set -euo pipefail

            # Extract the OCI image-layout index from the archive and read the
            # manifest digest. `tar` comes from the stdenv base path; a missing
            # index.json aborts here via `set -e`.
            tar -xOf ${cfg.archive} index.json > index.json
            digest="$(jq -r '.manifests[0].digest' index.json)"

            # Fabro references the image by content digest, so the value must be
            # a single `sha256:<64 lowercase hex>` line. Anything else (a missing
            # digest renders as the literal `null`) fails the build instead of
            # yielding a bogus image reference.
            if ! printf '%s' "$digest" | grep -Eqx 'sha256:[0-9a-f]{64}'; then
              echo "fabro-sandbox-image-digest: ${cfg.archive}: index.json manifest digest is not a single sha256:<64 hex> value: '$digest'" >&2
              exit 1
            fi

            printf '%s\n' "$digest" > "$out"
          '';
      description = ''
        Read-only text file holding the OCI manifest digest
        (`sha256:<hex>`) extracted from the archive's `index.json`. Fabro
        references the image as `<name>@<digest>`. The digest is a build
        artifact consumed at run time (embedded in the loader unit's
        `ExecStart`); it is never read during evaluation, so no import-from-
        derivation is triggered.
      '';
    };
  };
}
