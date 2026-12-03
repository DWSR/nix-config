# Metadata-only inventory for the no-direct-sops-unit-paths check.
#
# The function takes the evaluated `nixosConfigurations` attrset and returns
# only declarative strings: SOPS paths, enabled unit text, service lifecycle
# scripts, and the few named indirections (sshd host keys, nix-daemon builder
# settings). Every string loses its Nix store context before serialization so
# the consuming check never depends on a referenced derivation.
{ lib }:
let
  inherit (builtins)
    addErrorContext
    concatMap
    filter
    isAttrs
    isList
    isString
    unsafeDiscardStringContext
    ;

  scrub =
    value:
    if isString value then
      unsafeDiscardStringContext value
    else if isList value then
      map scrub value
    else if isAttrs value then
      builtins.mapAttrs (_: scrub) value
    else
      value;

  nonEmptyString = value: isString value && value != "";

  scriptFields = [
    "script"
    "preStart"
    "postStart"
    "reload"
    "preStop"
    "postStop"
  ];

  collectScripts =
    host: manager: services:
    concatMap (
      name:
      let
        service = services.${name};
      in
      if !(service.enable or true) then
        [ ]
      else
        concatMap (
          field:
          let
            value = addErrorContext "no-direct-sops-unit-paths: ${host}/${manager}/${name}.${field}" (
              service.${field} or ""
            );
          in
          if nonEmptyString value then
            [
              {
                inherit
                  host
                  manager
                  field
                  ;
                unit = "${name}.service";
                text = scrub value;
              }
            ]
          else
            [ ]
        ) scriptFields
    ) (builtins.attrNames services);

  collectUnits =
    host: manager: units:
    concatMap (
      name:
      if name == "sops-install-secrets.service" then
        # The provisioner itself is the only unit allowed to read the
        # decrypted manifest; never force its text.
        [ ]
      else
        let
          unit = units.${name};
        in
        if !(unit.enable or true) then
          [ ]
        else
          let
            text = addErrorContext "no-direct-sops-unit-paths: ${host}/${manager}/${name}.text" unit.text;
          in
          if text == null then
            [ ]
          else
            [
              {
                inherit
                  host
                  manager
                  ;
                unit = name;
                text = scrub text;
              }
            ]
    ) (builtins.attrNames units);

  collectSops =
    config:
    let
      sops = config.sops or { };
      collect =
        attrs:
        lib.mapAttrsToList (name: value: {
          inherit name;
          path = scrub value.path;
        }) attrs;
    in
    {
      secrets = collect (sops.secrets or { });
      templates = collect (sops.templates or { });
    };

  collectProjections =
    host: config:
    let
      openssh = config.services.openssh or { };
      hostKeys = openssh.hostKeys or [ ];
      settings = openssh.settings or { };
      explicitHostKeys =
        let
          value = settings.HostKey or null;
        in
        if value == null then
          [ ]
        else if isList value then
          value
        else
          [ value ];

      machineKeys = concatMap (
        machine:
        let
          value = machine.sshKey or null;
        in
        if value == null then [ ] else [ value ]
      ) (config.nix.buildMachines or [ ]);

      settingValues =
        name:
        let
          value = config.nix.settings.${name} or null;
        in
        if value == null then
          [ ]
        else if isList value then
          value
        else
          [ value ];

      fragment =
        unit: field: value:
        if nonEmptyString value then
          {
            inherit
              host
              unit
              field
              ;
            text = scrub value;
          }
        else
          null;
    in
    filter (value: value != null) (
      map (key: fragment "sshd.service" "sshd-config.HostKey" (key.path or null)) hostKeys
      ++ map (value: fragment "sshd.service" "sshd-config.HostKey" value) explicitHostKeys
      ++ map (value: fragment "nix-daemon.service" "nix.buildMachines.sshKey" value) machineKeys
      ++ map (value: fragment "nix-daemon.service" "nix.settings.builders" value) (
        settingValues "builders"
      )
      ++ map (value: fragment "nix-daemon.service" "nix.settings.netrc-file" value) (
        settingValues "netrc-file"
      )
    );

  hostInventory =
    name: host:
    let
      inherit (host) config;
    in
    {
      host = name;
      sops = collectSops config;
      managers = {
        system = {
          units = collectUnits name "system" config.systemd.units;
          scripts = collectScripts name "system" config.systemd.services;
        };
        user = {
          units = collectUnits name "user" config.systemd.user.units;
          scripts = collectScripts name "user" config.systemd.user.services;
        };
      };
      projections = collectProjections name config;
    };
in
hosts: {
  schema = 1;
  hosts = lib.mapAttrsToList hostInventory hosts;
}
