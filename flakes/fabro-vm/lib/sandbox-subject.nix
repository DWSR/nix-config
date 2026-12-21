# JSON subject report for the Fabro sandbox wiring. The root
# `fabro-sandbox-tests` check builds this from the real `fabro-vm` guest and
# the area fixtures build it from a neutral NixOS instantiation; the shared
# assertions in `tests/sandbox/` then read the same fields in both contexts.
{
  lib,
  pkgs,
  config,
  pins ? null,
  prewarm ? null,
  packages ? null,
}:
let
  cfg = config.fabro.sandboxImage;
  sandboxTools = pkgs.callPackage ../scripts/fabro-vm-tools/package.nix { };
  artifacts = (import ./sandbox-artifacts.nix).mkSandboxArtifacts { inherit pkgs config; };

  string = value: builtins.unsafeDiscardStringContext (toString value);
  drvPath = value: builtins.unsafeDiscardStringContext value.drvPath;

  # The loader/keeper/reconciler derivations the units must execute. These
  # are re-imported from the same script paths and option values so the
  # assertions compare the real unit ExecStart against the expected store
  # paths instead of trusting the unit text.
  scriptPath =
    file:
    string (
      import file (
        {
          inherit pkgs;
          inherit (cfg) name;
        }
        // lib.optionalAttrs (
          builtins.baseNameOf file == "fabro-sandbox-image-load.nix"
          || builtins.baseNameOf file == "fabro-sandbox-image-keep.nix"
          || builtins.baseNameOf file == "fabro-sandbox-env-reconcile.nix"
        ) { tools = sandboxTools; }
      )
    );

  requireService =
    name:
    assert lib.assertMsg (
      config.systemd.services ? ${name}
    ) "sandbox-subject: systemd.services.\"${name}\" is missing from the sandbox module.";
    config.systemd.services.${name};

  unitOf =
    name:
    let
      unit = requireService name;
    in
    {
      type = unit.serviceConfig.Type or null;
      remainAfterExit = unit.serviceConfig.RemainAfterExit or null;
      inherit (unit) wantedBy after requires;
      runtimeDirectory = unit.serviceConfig.RuntimeDirectory or null;
      environmentFile =
        if unit.serviceConfig ? EnvironmentFile then
          builtins.unsafeDiscardStringContext (toString unit.serviceConfig.EnvironmentFile)
        else
          null;
      execStart = builtins.unsafeDiscardStringContext (toString unit.serviceConfig.ExecStart);
      user = unit.serviceConfig.User or null;
      restart = unit.serviceConfig.Restart or null;
      restartSec = unit.serviceConfig.RestartSec or null;
    };

  image = {
    inherit (cfg) enable name tag;
    env = cfg.imageConfig.Env;
    cmd = cfg.imageConfig.Cmd;
    workingDir = cfg.imageConfig.WorkingDir;
    contentNames = map (package: package.pname or package.name) cfg.contents;
    copyToRootName = cfg.copyToRoot.name;
    copyToRootNames = map (package: package.pname or package.name) cfg.copyToRoot.paths;
    pathsToLink = cfg.copyToRoot.pathsToLink;
    archiveOutPath = string cfg.archive;
    archiveDrvPath = drvPath cfg.archive;
    archiveSystem = cfg.archive.system or "";
    digestOutPath = string cfg.digest;
    digestDrvPath = drvPath cfg.digest;
    digestBuildCommand = builtins.unsafeDiscardStringContext (cfg.digest.buildCommand or "");
    builderArgs =
      if (cfg.archive.passthru or { }) ? imageArgs then
        let
          args = cfg.archive.passthru.imageArgs;
        in
        {
          inherit (args) name tag config;
          copyToRootName = args.copyToRoot.name;
        }
      else
        null;
  };
in
{
  mounts = config.virtualisation.containers.containersConf.settings.containers.mounts;
  loader = unitOf "fabro-sandbox-image-load";
  keeper = unitOf "fabro-sandbox-image-keep";
  reconciler = unitOf "fabro-sandbox-env";
  scripts = {
    loader = scriptPath ../scripts/fabro-sandbox-image-load.nix;
    keeper = scriptPath ../scripts/fabro-sandbox-image-keep.nix;
    reconciler = scriptPath ../scripts/fabro-sandbox-env-reconcile.nix;
  };
  fabro = {
    after = config.systemd.services.fabro.after;
    wants = config.systemd.services.fabro.wants;
  };
  inherit image;
  sopsFabroEnv = toString config.sops.templates."fabro-env".path;
  systemPackageNames = map (package: package.name or "") config.environment.systemPackages;
  systemPackages = map (package: {
    name = package.name or "";
    path = string package;
  }) config.environment.systemPackages;
  extraDependenciesCount = builtins.length config.system.extraDependencies;
  artifacts = {
    imageDrvPath = drvPath artifacts.image;
    digestDrvPath = drvPath artifacts.digest;
    smokeOutPath = string artifacts.smoke;
    smokeName = artifacts.smoke.name or "";
    verifyDrvPath = drvPath artifacts.verify;
    verifyOutPath = string artifacts.verify;
    identity = {
      image = artifacts.image.drvPath == cfg.archive.drvPath;
      digest = artifacts.digest.drvPath == cfg.digest.drvPath;
    };
  };
}
// lib.optionalAttrs (pins != null) { inherit pins; }
// lib.optionalAttrs (prewarm != null) { inherit prewarm; }
// lib.optionalAttrs (packages != null) { inherit packages; }
