# Shared constructors for the Fabro sandbox artifacts. Root's published
# `packages.aarch64-linux.fabro-sandbox-*` selectors and the area fixtures
# call these functions, so the archive/digest identity contract and the smoke
# and verify executables have one implementation.
let
  mkSandboxSmoke =
    { pkgs, name }:
    import ../scripts/fabro-sandbox-smoke.nix {
      inherit pkgs name;
      tools = pkgs.callPackage ../scripts/fabro-vm-tools/package.nix { };
    };

  mkSandboxVerify =
    {
      pkgs,
      name,
      archive,
      digest,
    }:
    import ../scripts/fabro-sandbox-verify.nix {
      inherit
        pkgs
        name
        archive
        digest
        ;
      smoke = mkSandboxSmoke { inherit pkgs name; };
      tools = pkgs.callPackage ../scripts/fabro-vm-tools/package.nix { };
    };

  # The configured image's four operator-facing artifacts. `image` and
  # `digest` are the module-owned derivations; `smoke` and `verify` are the
  # scripts bound to that image name and those exact store paths.
  mkSandboxArtifacts =
    { pkgs, config }:
    let
      cfg = config.fabro.sandboxImage;
    in
    {
      image = cfg.archive;
      inherit (cfg) digest;
      smoke = mkSandboxSmoke {
        inherit pkgs;
        inherit (cfg) name;
      };
      verify = mkSandboxVerify {
        inherit pkgs;
        inherit (cfg) name archive digest;
      };
    };
in
{
  inherit
    mkSandboxArtifacts
    mkSandboxSmoke
    mkSandboxVerify
    ;
}
