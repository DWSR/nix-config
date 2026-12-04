{
  lib,
}:
let
  inherit (builtins)
    attrNames
    concatStringsSep
    filter
    getContext
    isAttrs
    isList
    isString
    map
    unsafeDiscardStringContext
    ;

  contextKeys = value: attrNames (getContext value);

  textValue =
    value:
    if isAttrs value then
      value.text or ""
    else if isString value then
      value
    else
      "";

  joinCommands =
    value:
    if isList value then
      concatStringsSep "\n" value
    else if isString value then
      value
    else
      "";

  artifact =
    field: manifests: value:
    let
      text = textValue value;
    in
    if text == "" then
      null
    else
      {
        inherit field manifests;
        context = contextKeys text;
        text = unsafeDiscardStringContext text;
      };

  manifestInfo = manifest: {
    path = unsafeDiscardStringContext "${manifest}";
    pathContext = contextKeys "${manifest}";
    context = contextKeys manifest.text;
    text = unsafeDiscardStringContext manifest.text;
  };

  manifestArtifact =
    field: info:
    if info == null then
      null
    else
      {
        inherit field;
        manifests = [ ];
        inherit (info) context text;
      };

  manifestTags = manifest: if manifest == null then [ ] else [ "main" ];

  usersTags = manifest: if manifest == null then [ ] else [ "users" ];

  serviceArtifact =
    service: field: manifests: value:
    if service == null then null else artifact field manifests value;

  renderHost =
    entry:
    let
      config = entry.config.config;
      secrets = config.sops.secrets or { };
      sopsFiles = lib.mapAttrsToList (name: secret: {
        inherit name;
        neededForUsers = secret.neededForUsers or false;
        path = unsafeDiscardStringContext "${secret.sopsFile}";
        context = contextKeys "${secret.sopsFile}";
      }) secrets;
      usersActive = lib.any (secret: secret.neededForUsers or false) (lib.attrValues secrets);
      mainManifest =
        if config.system.build ? sops-nix-manifest then
          manifestInfo config.system.build.sops-nix-manifest
        else
          null;
      usersManifest =
        if usersActive && config.system.build ? sops-nix-users-manifest then
          manifestInfo config.system.build.sops-nix-users-manifest
        else
          null;
      service = config.systemd.services.sops-install-secrets or null;
      serviceActive = service != null && (service.enable or true);
      activeService = if serviceActive then service else null;
      serviceConfig = if activeService == null then { } else activeService.serviceConfig or { };
      execStart = joinCommands (serviceConfig.ExecStart or [ ]);
      scriptTags = if execStart == "" then manifestTags mainManifest else [ ];
      activation = config.system.activationScripts or { };
      launchd = config.launchd.daemons or { };
      homeManagerUsers = config.home-manager.users or { };
      postActivationIsHomeManagerFree = homeManagerUsers == { };
      mainTags = manifestTags mainManifest;
      userTags = usersTags usersManifest;
      nixosArtifacts = [
        (manifestArtifact "system.build.sops-nix-manifest.text" mainManifest)
        (manifestArtifact "system.build.sops-nix-users-manifest.text" usersManifest)
        (serviceArtifact activeService "systemd.services.sops-install-secrets.preStart" [ ] (
          activeService.preStart or ""
        ))
        (serviceArtifact activeService "systemd.services.sops-install-secrets.postStart" [ ] (
          activeService.postStart or ""
        ))
        (serviceArtifact activeService "systemd.services.sops-install-secrets.script" scriptTags (
          activeService.script or ""
        ))
        (serviceArtifact activeService "systemd.services.sops-install-secrets.serviceConfig.ExecStart"
          mainTags
          execStart
        )
        (serviceArtifact activeService "systemd.services.sops-install-secrets.serviceConfig.ExecStartPre"
          [ ]
          (joinCommands (serviceConfig.ExecStartPre or [ ]))
        )
        (serviceArtifact activeService "systemd.services.sops-install-secrets.serviceConfig.ExecStartPost"
          [ ]
          (joinCommands (serviceConfig.ExecStartPost or [ ]))
        )
        (artifact "system.activationScripts.setupSecrets.text" mainTags (activation.setupSecrets or ""))
        (artifact "system.activationScripts.setupSecretsForUsers.text" userTags (
          activation.setupSecretsForUsers or ""
        ))
      ];
      darwinArtifacts = [
        (manifestArtifact "system.build.sops-nix-manifest.text" mainManifest)
        (manifestArtifact "system.build.sops-nix-users-manifest.text" usersManifest)
        (artifact "launchd.daemons.sops-install-secrets.command" mainTags (
          launchd.sops-install-secrets.command or ""
        ))
        (artifact "launchd.daemons.sops-install-secrets-for-users.command" userTags (
          launchd.sops-install-secrets-for-users.command or ""
        ))
        (
          if postActivationIsHomeManagerFree then
            artifact "system.activationScripts.postActivation.text" (mainTags ++ userTags) (
              activation.postActivation or ""
            )
          else
            null
        )
      ];
      artifacts = if entry.kind == "nixos" then nixosArtifacts else darwinArtifacts;
    in
    {
      host = entry.name;
      inherit (entry) kind;
      system = entry.config.pkgs.stdenv.hostPlatform.system;
      manifests = {
        main = mainManifest;
        users = usersManifest;
      };
      inherit sopsFiles;
      artifacts = filter (value: value != null) artifacts;
    };
in
{
  mkInventory =
    { hosts }:
    {
      schema = 1;
      hosts = map renderHost hosts;
    };
}
