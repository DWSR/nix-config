{
  pkgs,
  nixpkgs,
  ...
}:
let
  inherit (pkgs) lib;

  # The shared neutral NixOS fixture: the exported sandbox modules instantiated
  # with fixture packages, a capturing image builder, and no root guest values.
  fixture = import ../../checks/lib/sandbox-fixture.nix { inherit pkgs nixpkgs; };

  inherit (fixture) subject;

  readSource = path: builtins.readFile path;

  sandboxSource = readSource ../../sandbox.nix;
  fabroSource = readSource ../../fabro.nix;

  contains = fragment: text: lib.hasInfix fragment text;

  # The baseline reads the fabro settings as `run = { ... environment.id =
  # "default"; ... }`; extract that block so the assertion cannot match an
  # `environment.id` line elsewhere in the module.
  runBlock =
    let
      afterRun = lib.splitString "run = {" fabroSource;
    in
    if builtins.length afterRun < 2 then
      null
    else
      let
        beforeClose = lib.splitString "};" (builtins.elemAt afterRun 1);
      in
      if builtins.length beforeClose < 2 then null else builtins.head beforeClose;

  # The baseline requires `tar -xOf ... index.json` as one command line, so the
  # check must see both tokens in order on the same line.
  digestReadsIndex =
    command:
    lib.any (line: builtins.match ".*tar -xOf .* index\\.json.*" line != null) (
      lib.splitString "\n" command
    );

  hasName =
    names: name: lib.any (candidate: candidate == name || lib.hasPrefix "${name}-" candidate) names;
in
{
  suites."fabro-vm/sandbox-rules".tests = [
    {
      name = "the loader unit is a podman-gated oneshot embedding both store paths";
      type = "assertions";
      assertions = {
        "the loader unit runs once" = subject.loader.type == "oneshot";
        "the loader unit remains after exit" = subject.loader.remainAfterExit == true;
        "the loader unit is wanted by multi-user.target" =
          lib.elem "multi-user.target" subject.loader.wantedBy;
        "the loader unit is ordered after the podman socket" =
          lib.elem "podman.socket" subject.loader.after;
        "the loader unit requires the podman socket" = lib.elem "podman.socket" subject.loader.requires;
        "the loader unit owns the runtime directory" = subject.loader.runtimeDirectory == "fabro-sandbox";
        "the loader unit executes the loader script" =
          contains subject.scripts.loader subject.loader.execStart;
        "the loader unit embeds the archive store path" =
          contains subject.image.archiveOutPath subject.loader.execStart;
        "the loader unit embeds the digest store path" =
          contains subject.image.digestOutPath subject.loader.execStart;
      };
    }
    {
      name = "fabro.service is ordered after and wants the loader";
      type = "assertions";
      assertions = {
        "fabro.service is ordered after the loader" =
          lib.elem "fabro-sandbox-image-load.service" subject.fabro.after;
        "fabro.service wants the loader" = lib.elem "fabro-sandbox-image-load.service" subject.fabro.wants;
      };
    }
    {
      name = "the keeper unit re-pins the loaded image against the store prune";
      type = "assertions";
      assertions = {
        "the keeper unit is a simple service" = subject.keeper.type == "simple";
        "the keeper unit always restarts" = subject.keeper.restart == "always";
        "the keeper unit restarts after five seconds" = subject.keeper.restartSec == 5;
        "the keeper unit is wanted by multi-user.target" =
          lib.elem "multi-user.target" subject.keeper.wantedBy;
        "the keeper unit is ordered after the loader" =
          lib.elem "fabro-sandbox-image-load.service" subject.keeper.after;
        "the keeper unit requires the loader" =
          lib.elem "fabro-sandbox-image-load.service" subject.keeper.requires;
        "the keeper unit executes the keeper script" =
          contains subject.scripts.keeper subject.keeper.execStart;
        "the keeper unit embeds the digest store path" =
          contains subject.image.digestOutPath subject.keeper.execStart;
      };
    }
    {
      name = "the reconciler unit is a oneshot after fabro.service and the loader";
      type = "assertions";
      assertions = {
        "the reconciler unit runs once" = subject.reconciler.type == "oneshot";
        "the reconciler unit remains after exit" = subject.reconciler.remainAfterExit == true;
        "the reconciler unit is wanted by multi-user.target" =
          lib.elem "multi-user.target" subject.reconciler.wantedBy;
        "the reconciler unit is ordered after fabro.service" =
          lib.elem "fabro.service" subject.reconciler.after;
        "the reconciler unit is ordered after the loader" =
          lib.elem "fabro-sandbox-image-load.service" subject.reconciler.after;
        "the reconciler unit requires fabro.service" = lib.elem "fabro.service" subject.reconciler.requires;
        "the reconciler unit requires the loader" =
          lib.elem "fabro-sandbox-image-load.service" subject.reconciler.requires;
        "the reconciler unit reads the rendered fabro environment" =
          subject.reconciler.environmentFile == subject.sopsFabroEnv;
        "the reconciler unit runs as the guest user" = subject.reconciler.user == null;
        "the reconciler unit executes the reconciler script" =
          contains subject.scripts.reconciler subject.reconciler.execStart;
      };
    }
    {
      name = "containers.conf mounts the host store read-only and the daemon socket";
      type = "unit";
      expected = lib.sort (a: b: a < b) [
        "type=bind,source=/nix/store,destination=/nix/store,ro"
        "type=bind,source=/nix/var/nix/daemon-socket,destination=/nix/var/nix/daemon-socket"
        "type=tmpfs,destination=/tmp"
      ];
      actual = lib.sort (a: b: a < b) subject.mounts;
    }
    {
      name = "the guest installs the smoke and verify executables";
      type = "assertions";
      assertions = {
        "the guest installs the smoke script" = lib.elem "fabro-sandbox-smoke" subject.systemPackageNames;
        "the guest installs the verify script" = lib.elem "fabro-sandbox-verify" subject.systemPackageNames;
      };
    }
    {
      name = "the sandbox image is enabled and pinned to the local name and tag";
      type = "assertions";
      assertions = {
        "the sandbox image is enabled" = subject.image.enable == true;
        "the sandbox image name is local" = subject.image.name == "localhost/fabro-sandbox";
        "the sandbox image tag is latest" = subject.image.tag == "latest";
      };
    }
    {
      name = "the image config puts bash on PATH and points nix at the host daemon";
      type = "assertions";
      assertions = {
        "the image config includes the PATH override" = lib.elem "PATH=/bin" subject.image.env;
        "the image config points nix at the daemon" = lib.elem "NIX_REMOTE=daemon" subject.image.env;
        "the image config enables the experimental features" =
          lib.elem "NIX_CONFIG=experimental-features = nix-command flakes" subject.image.env;
        "the image config sets a temporary home" = lib.elem "HOME=/tmp" subject.image.env;
        "the image config sets the nix cache" = lib.elem "XDG_CACHE_HOME=/tmp/nix-cache" subject.image.env;
        "the image config sets the CA bundle" =
          lib.elem "SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt" subject.image.env;
        "the image command is bash" = subject.image.cmd == [ "/bin/bash" ];
        "the image working directory is root" = subject.image.workingDir == "/";
      };
    }
    {
      name = "copyToRoot exposes the tools on /bin, the CA bundle, and /usr/bin/env";
      type = "assertions";
      assertions = {
        "the image contents carry kiro-spec" = hasName subject.image.contentNames "kiro-spec";
        "the image copyToRoot carries kiro-spec" = hasName subject.image.copyToRootNames "kiro-spec";
        "the image copyToRoot carries every expected tool" =
          lib.all (name: hasName subject.image.copyToRootNames name)
            [
              "bash"
              "git"
              "gh"
              "coreutils"
              "findutils"
              "gnugrep"
              "gnused"
              "python3"
              "nix"
              "util-linux"
              "nss-cacert"
              "ripgrep"
              "gawk"
              "jq"
              "curl"
              "kiro-spec"
              "fabro"
              "fabro-sandbox-usr-bin-env"
            ];
        "the image root is the sandbox root" = subject.image.copyToRootName == "fabro-sandbox-root";
        "the image links /bin" = lib.elem "/bin" subject.image.pathsToLink;
        "the image links the CA bundle directory" = lib.elem "/etc/ssl/certs" subject.image.pathsToLink;
        "the image links /usr/bin" = lib.elem "/usr/bin" subject.image.pathsToLink;
        "the image contents mirror copyToRoot" =
          lib.sort (a: b: a < b) subject.image.contentNames
          == lib.sort (a: b: a < b) subject.image.copyToRootNames;
      };
    }
    {
      name = "the archive is an aarch64-linux OCI image tarball";
      type = "assertions";
      assertions = {
        "the archive targets the guest system" = subject.image.archiveSystem == "aarch64-linux";
        "the archive is a nix-image tarball" =
          contains "nix-image-" subject.image.archiveOutPath
          && lib.hasSuffix ".tar" subject.image.archiveOutPath;
      };
    }
    {
      name = "the digest derivation reads index.json and writes a sha256 line";
      type = "assertions";
      assertions = {
        "the digest derivation reads index.json" = digestReadsIndex subject.image.digestBuildCommand;
        "the digest derivation selects the manifest digest" =
          contains "jq -r '.manifests[0].digest'" subject.image.digestBuildCommand;
        "the digest derivation writes a sha256 value" = contains "sha256:" subject.image.digestBuildCommand;
        "the digest derivation writes its output file" =
          contains "\"$out\"" subject.image.digestBuildCommand;
      };
    }
    {
      name = "the shared artifact constructors bind the image, digest, smoke, and verify";
      type = "assertions";
      assertions = {
        "the artifact image is the configured archive" =
          subject.artifacts.imageDrvPath == subject.image.archiveDrvPath;
        "the artifact digest is the configured digest" =
          subject.artifacts.digestDrvPath == subject.image.digestDrvPath;
        "the artifact smoke is the fabro-sandbox-smoke script" =
          subject.artifacts.smokeName == "fabro-sandbox-smoke";
        "the artifact image identity matches" = subject.artifacts.identity.image == true;
        "the artifact digest identity matches" = subject.artifacts.identity.digest == true;
      };
    }
    {
      name = "the standalone builder receives the declared image identity";
      type = "assertions";
      assertions = {
        "the fixture image passed its builder arguments" = subject.image.builderArgs != null;
        "the builder receives the image name" =
          subject.image.builderArgs != null && subject.image.builderArgs.name == subject.image.name;
        "the builder receives the image tag" =
          subject.image.builderArgs != null && subject.image.builderArgs.tag == subject.image.tag;
        "the builder receives the copyToRoot name" =
          subject.image.builderArgs != null
          && subject.image.builderArgs.copyToRootName == subject.image.copyToRootName;
        "the builder receives the PATH config" =
          subject.image.builderArgs != null && lib.elem "PATH=/bin" subject.image.builderArgs.config.Env;
      };
    }
    {
      name = "the guest prewarm manifest stays in system.extraDependencies";
      type = "assertions";
      assertions = {
        "the guest has one extra dependency" = subject.extraDependenciesCount == 1;
        "the guest imports the prewarm derivation" =
          contains "prewarmFlakeInputs = import ./scripts/fabro-sandbox-prewarm.nix" sandboxSource;
        "the guest binds the flake input sources" = contains "sources = flakeInputSources;" sandboxSource;
        "the guest roots the prewarm in extraDependencies" =
          contains "system.extraDependencies = [ prewarmFlakeInputs ];" sandboxSource;
      };
    }
    {
      name = "the fabro settings target the default environment";
      type = "assertions";
      assertions."the fabro module pins the default environment" =
        runBlock != null && contains "environment.id = \"default\";" runBlock;
    }
  ];
}
