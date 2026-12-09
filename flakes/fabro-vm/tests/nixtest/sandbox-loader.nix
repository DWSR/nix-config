{
  pkgs,
  nixpkgs,
  ...
}:
let
  inherit (pkgs) lib;

  # The neutral sandbox subject for the archive/digest binding case. The
  # source contracts read the area scripts directly so the assertions ignore
  # the surrounding Nix and only inspect the rendered shell body.
  fixture = import ../../checks/lib/sandbox-fixture.nix { inherit pkgs nixpkgs; };

  readSource = path: builtins.readFile path;

  # A `writeShellApplication` source embeds its rendered shell body in
  # `text = ''...'';`. Return only that body so behavioural assertions ignore
  # the surrounding Nix and the file's header comments.
  shellText =
    moduleSource:
    let
      markerParts = lib.splitString "text = ''" moduleSource;
    in
    if builtins.length markerParts < 2 then
      throw "script must define a writeShellApplication text block"
    else
      let
        bodyAndRest = builtins.elemAt markerParts 1;
        terminatorParts = lib.splitString "'';" bodyAndRest;
      in
      if builtins.length terminatorParts < 2 then
        throw "script text block must be terminated with '';"
      else
        builtins.head terminatorParts;

  loaderSource = readSource ../../scripts/fabro-sandbox-image-load.nix;
  keeperSource = readSource ../../scripts/fabro-sandbox-image-keep.nix;
  reconcilerSource = readSource ../../scripts/fabro-sandbox-env-reconcile.nix;
  smokeSource = readSource ../../scripts/fabro-sandbox-smoke.nix;
  sandboxSource = readSource ../../sandbox.nix;

  loader = shellText loaderSource;
  keeper = shellText keeperSource;
  reconciler = shellText reconcilerSource;
  smoke = shellText smokeSource;

  contains = fragment: text: lib.hasInfix fragment text;

  excludes = fragments: text: lib.all (fragment: !(contains fragment text)) fragments;

  # The baseline matches `\bsmokeScript\b`/`\bverifyScript\b`; split the block
  # on non-word characters so a longer identifier cannot satisfy the token.
  hasWord =
    word: text:
    lib.any (part: builtins.isString part && part == word) (builtins.split "[^A-Za-z0-9_]" text);

  sandboxPackagesBlock =
    let
      parts = lib.splitString "environment.systemPackages = [" sandboxSource;
    in
    if builtins.length parts < 2 then
      null
    else
      let
        bracketParts = lib.splitString "]" (builtins.elemAt parts 1);
      in
      if builtins.length bracketParts < 2 then null else builtins.head bracketParts;
in
{
  suites."fabro-vm/sandbox-loader".tests = [
    {
      name = "loader is a writeShellApplication with the podman/coreutils runtime";
      type = "assertions";
      assertions = {
        "the loader is a writeShellApplication" = contains "pkgs.writeShellApplication {" loaderSource;
        "the loader is named fabro-sandbox-image-load" =
          contains "name = \"fabro-sandbox-image-load\";" loaderSource;
        "the loader runtime inputs include podman" = contains "pkgs.podman" loaderSource;
        "the loader runtime inputs include coreutils" = contains "pkgs.coreutils" loaderSource;
        "the loader takes the image name argument" = contains "{ pkgs, name }:" loaderSource;
      };
    }
    {
      name = "loader loads the archive into the local podman store";
      type = "assertions";
      assertions."the loader runs podman load against the archive" =
        contains "podman load -i \"$archive\"" loader;
    }
    {
      name = "loader verifies the immutable digest reference and fails on it";
      type = "assertions";
      assertions = {
        "the loader forms the digest reference" = contains "ref=\"\${name}@$digest\"" loader;
        "the loader verifies the local image reference" = contains "podman image exists \"$ref\"" loader;
        "the loader fails when the reference is missing" = contains "exit 1" loader;
      };
    }
    {
      name = "loader records the digest for the reconciler and smoke check";
      type = "assertions";
      assertions = {
        "the loader writes the runtime digest file" = contains "/run/fabro-sandbox/digest" loader;
        "the loader makes the digest readable" = contains "chmod 0644" loader;
      };
    }
    {
      name = "loader never pushes to or contacts a registry";
      type = "assertions";
      assertions."the loader body contains no registry operation" = excludes [
        "push"
        "skopeo"
        "tls-verify"
        "podman pull"
        "docker pull"
      ] loader;
    }
    {
      name = "keeper is a writeShellApplication with the podman/coreutils runtime";
      type = "assertions";
      assertions = {
        "the keeper is a writeShellApplication" = contains "pkgs.writeShellApplication {" keeperSource;
        "the keeper is named fabro-sandbox-image-keep" =
          contains "name = \"fabro-sandbox-image-keep\";" keeperSource;
        "the keeper runtime inputs include podman" = contains "pkgs.podman" keeperSource;
        "the keeper runtime inputs include coreutils" = contains "pkgs.coreutils" keeperSource;
        "the keeper takes the image name argument" = contains "{ pkgs, name }:" keeperSource;
      };
    }
    {
      name = "keeper reads the declared digest to form the immutable reference";
      type = "assertions";
      assertions = {
        "the keeper reads the digest file argument" = contains "digest_file=\"$1\"" keeper;
        "the keeper forms the digest reference" =
          contains "ref=\"\${name}@$(cat \"$digest_file\")\"" keeper;
        "the keeper fails when the reference is missing" = contains "exit 1" keeper;
      };
    }
    {
      name = "keeper fails on a missing image rather than pulling it";
      type = "assertions";
      assertions = {
        "the keeper verifies the local image reference" = contains "podman image exists \"$ref\"" keeper;
        "the keeper never pulls a missing image" = contains "--pull=never" keeper;
      };
    }
    {
      name = "keeper replaces any stale keeper and runs the container in the foreground";
      type = "assertions";
      assertions = {
        "the keeper removes a stale keeper container" =
          contains "podman rm --force --ignore fabro-sandbox-image-keep" keeper;
        "the keeper execs the foreground container" =
          contains "exec podman run --rm --name fabro-sandbox-image-keep --pull=never" keeper;
        "the keeper payload traps TERM and waits" =
          contains "\"$ref\" /bin/bash -c \"trap 'exit 0' TERM; sleep infinity & wait\"" keeper;
      };
    }
    {
      name = "keeper never pushes to or contacts a registry";
      type = "assertions";
      assertions."the keeper body contains no registry operation" = excludes [
        "push"
        "skopeo"
        "tls-verify"
        "podman pull"
        "docker pull"
      ] keeper;
    }
    {
      name = "reconciler is a writeShellApplication with the curl/jq/coreutils runtime";
      type = "assertions";
      assertions = {
        "the reconciler is a writeShellApplication" =
          contains "pkgs.writeShellApplication {" reconcilerSource;
        "the reconciler is named fabro-sandbox-env-reconcile" =
          contains "name = \"fabro-sandbox-env-reconcile\";" reconcilerSource;
        "the reconciler runtime inputs include curl" = contains "pkgs.curl" reconcilerSource;
        "the reconciler runtime inputs include jq" = contains "pkgs.jq" reconcilerSource;
        "the reconciler runtime inputs include coreutils" = contains "pkgs.coreutils" reconcilerSource;
        "the reconciler takes the image name argument" = contains "{ pkgs, name }:" reconcilerSource;
      };
    }
    {
      name = "reconciler forms the declared reference from the name and recorded digest";
      type = "assertions";
      assertions = {
        "the reconciler forms the digest reference" = contains "ref=\"\${name}@" reconciler;
        "the reconciler reads the runtime digest file" = contains "/run/fabro-sandbox/digest" reconciler;
        "the reconciler reads the digest through the file" = contains "cat \"$digest_file\"" reconciler;
      };
    }
    {
      name = "reconciler GETs the default environment with the dev token";
      type = "assertions";
      assertions = {
        "the reconciler targets the default environment" = contains "/environments/default" reconciler;
        "the reconciler authenticates with the dev token" =
          contains "Authorization: Bearer $FABRO_DEV_TOKEN" reconciler;
      };
    }
    {
      name = "reconciler reports declared/persisted when the environment is missing";
      type = "assertions";
      assertions = {
        "the reconciler reports the missing persisted reference" =
          contains "declared=$ref persisted=<missing>" reconciler;
        "the reconciler singles out the 404 status" = contains "\"404\"" reconciler;
      };
    }
    {
      name = "reconciler reads the revision and the persisted image reference";
      type = "assertions";
      assertions = {
        "the reconciler reads the persisted revision" = contains ".revision" reconciler;
        "the reconciler reads the persisted image reference" = contains ".image.docker" reconciler;
      };
    }
    {
      name = "reconciler is idempotent when the persisted reference already matches";
      type = "assertions";
      assertions = {
        "the reconciler compares the persisted and declared references" =
          contains "\"$persisted\" = \"$ref\"" reconciler;
        "the reconciler exits successfully without a write" = contains "exit 0" reconciler;
      };
    }
    {
      name = "reconciler PUTs with the quoted If-Match revision";
      type = "assertions";
      assertions = {
        "the reconciler updates the environment with PUT" = contains "-X PUT" reconciler;
        "the reconciler guards the update with If-Match" =
          contains "If-Match: \\\"$revision\\\"" reconciler;
      };
    }
    {
      name = "reconciler builds the replace body from the persisted environment";
      type = "assertions";
      assertions."the reconciler rewrites only the image docker reference" =
        contains "del(.id, .revision) | .image.docker = $ref" reconciler;
    }
    {
      name = "reconciler reports both references and the HTTP status on failure";
      type = "assertions";
      assertions = {
        "the reconciler reports both references" = contains "declared=$ref persisted=$persisted" reconciler;
        "the reconciler reports the HTTP status" =
          contains "HTTP $status" reconciler || contains "HTTP $put_status" reconciler;
      };
    }
    {
      name = "smoke script is a writeShellApplication with the podman/coreutils runtime";
      type = "assertions";
      assertions = {
        "the smoke script is a writeShellApplication" = contains "pkgs.writeShellApplication {" smokeSource;
        "the smoke script is named fabro-sandbox-smoke" =
          contains "name = \"fabro-sandbox-smoke\";" smokeSource;
        "the smoke script runtime inputs include podman" = contains "pkgs.podman" smokeSource;
        "the smoke script runtime inputs include coreutils" = contains "pkgs.coreutils" smokeSource;
        "the smoke script takes the image name argument" = contains "{ pkgs, name }:" smokeSource;
      };
    }
    {
      name = "smoke script defaults the reference to the recorded image digest";
      type = "assertions";
      assertions = {
        "the smoke script reads the runtime digest file" = contains "/run/fabro-sandbox/digest" smoke;
        "the smoke script forms the digest reference" = contains "ref=\"\${name}@$" smoke;
      };
    }
    {
      name = "smoke script runs the home, env, tools, certs, store, daemon, and registry probes";
      type = "assertions";
      assertions = {
        "the smoke script probes the home directory" =
          contains "probe home 'test -n \"$HOME\"; test -d \"$HOME\"; test -w \"$HOME\"'" smoke;
        "the smoke script probes /usr/bin/env" =
          contains "probe usr-bin-env '/usr/bin/env sh -c \"exit 0\"'" smoke;
        "the smoke script probes the language and agent tools" =
          contains "bash --version; git --version; gh --version; python3 --version; command -v find; command -v grep; command -v nix; command -v setsid" smoke;
        "the smoke script probes the workflow agent tools" =
          contains "probe agent-tools 'rg --version; awk --version; jq --version; curl --version; sed --version'" smoke;
        "the smoke script probes the CA bundle" = contains "test -s /etc/ssl/certs/ca-bundle.crt" smoke;
        "the smoke script probes the host store mount" = contains "test -e /nix/store; ls /nix/store" smoke;
        "the smoke script probes the Nix daemon" = contains "nix store ping" smoke;
        "the smoke script probes the flake registry" =
          contains "probe nix-registry 'nix registry list >/dev/null'" smoke;
        "the smoke script runs the image by reference" =
          contains "podman run --rm \"$ref\" /bin/bash -c" smoke;
      };
    }
    {
      name = "smoke script gates the network-dependent nix shell probe";
      type = "assertions";
      assertions = {
        "the network probe is gated by the smoke network variable" =
          contains "FABRO_SANDBOX_SMOKE_NETWORK" smoke;
        "the network probe runs hello from nixpkgs" =
          contains "probe nix-shell 'nix shell nixpkgs#hello --command hello'" smoke;
      };
    }
    {
      name = "smoke script banners each step and names the failed step";
      type = "assertions";
      assertions = {
        "the smoke script banners each step" = contains "fabro-sandbox-smoke: [%s]" smoke;
        "the smoke script names the failed step" = contains "step %s failed" smoke;
        "the smoke script exits nonzero on failure" = contains "exit 1" smoke;
      };
    }
    {
      name = "the guest installs the smoke and verify scripts in environment.systemPackages";
      type = "assertions";
      assertions = {
        "the guest imports the smoke script" = contains "scripts/fabro-sandbox-smoke.nix" sandboxSource;
        "the guest imports the verify script" = contains "scripts/fabro-sandbox-verify.nix" sandboxSource;
        "the guest declares environment.systemPackages" = sandboxPackagesBlock != null;
        "the guest installs the smoke script" =
          sandboxPackagesBlock != null && hasWord "smokeScript" sandboxPackagesBlock;
        "the guest installs the verify script" =
          sandboxPackagesBlock != null && hasWord "verifyScript" sandboxPackagesBlock;
      };
    }
    {
      name = "the configured archive and digest remain bound to the image";
      type = "assertions";
      assertions = {
        "the image archive targets the guest system" =
          fixture.subject.image.archiveSystem == "aarch64-linux";
        "the digest derivation reads the manifest digest" =
          contains "jq -r '.manifests[0].digest'" fixture.subject.image.digestBuildCommand;
      };
    }
  ];
}
