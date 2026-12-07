{
  config,
  lib,
  pkgs,
  ...
}@args:

let
  specPkgs = args.specPkgs or pkgs;
  imageSourceType = lib.types.submodule {
    options = {
      existingImage = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = "An existing container image reference.";
      };

      derivation = lib.mkOption {
        type = lib.types.nullOr lib.types.package;
        default = null;
        description = "A derivation that produces a container image.";
      };
    };
  };

  containerType = lib.types.submodule {
    options = {
      config = lib.mkOption {
        type = lib.types.json;
        default = { };
        description = "Open JSON-compatible container configuration.";
      };

      image = lib.mkOption {
        type = imageSourceType;
        default = { };
        description = "The image source for this container.";
      };
    };
  };

  machineType = lib.types.submodule {
    options = {
      config = lib.mkOption {
        type = lib.types.json;
        default = { };
        description = "Open JSON-compatible Fly Machine configuration.";
      };

      image = lib.mkOption {
        type = imageSourceType;
        default = { };
        description = "The image source for a single-container Machine.";
      };

      containers = lib.mkOption {
        type = lib.types.attrsOf containerType;
        default = { };
        description = "Containers keyed by stable logical container name.";
      };

      deployContainer = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = "The named container whose image is used for app deployment.";
      };
    };
  };

  sopsSecretType = lib.types.submodule {
    options.key = lib.mkOption {
      type = lib.types.str;
      description = "The SOPS key that supplies this environment value.";
    };
  };

  sopsType = lib.types.submodule {
    options = {
      defaultSopsFile = lib.mkOption {
        type = lib.types.nullOr lib.types.path;
        default = null;
        description = "The encrypted SOPS file that supplies every declared secret.";
      };

      secrets = lib.mkOption {
        type = lib.types.attrsOf sopsSecretType;
        default = { };
        description = "Fly environment names mapped to their SOPS keys.";
      };
    };
  };

  hasExactlyOneImageSource =
    source:
    (source.existingImage != null) != (source.derivation != null)
    && (source.existingImage == null || source.existingImage != "");

  serializeImageSource =
    source:
    if source.existingImage != null then
      { inherit (source) existingImage; }
    else
      { derivation = toString source.derivation; };

  serializeMachine =
    name: machine:
    let
      containerNames = builtins.attrNames machine.containers;
      hasContainers = containerNames != [ ];
      deployContainerIsValid =
        if machine.deployContainer == null then
          builtins.length containerNames <= 1
        else
          hasContainers
          && builtins.hasAttr machine.deployContainer machine.containers
          && machine.deployContainer != ""
          && hasExactlyOneImageSource machine.containers.${machine.deployContainer}.image;
      serializedContainers = builtins.mapAttrs (_: container: {
        inherit (container) config;
        image = serializeImageSource container.image;
      }) machine.containers;
      serializedImage = serializeImageSource machine.image;
    in
    assert lib.asserts.assertMsg
      (
        if hasContainers then
          !hasExactlyOneImageSource machine.image
          && machine.image.existingImage == null
          && machine.image.derivation == null
          && lib.all (container: hasExactlyOneImageSource container.image) (
            builtins.attrValues machine.containers
          )
        else
          hasExactlyOneImageSource machine.image
      )
      "Fly Machine '${name}' must use exactly one image source for each required image, and cannot mix Machine and container image declarations.";
    assert lib.asserts.assertMsg deployContainerIsValid
      "Fly Machine '${name}' must select an existing deployContainer when it has multiple containers.";
    {
      inherit (machine) config;
      containers = serializedContainers;
    }
    // (if hasContainers then { } else { image = serializedImage; })
    // (if machine.deployContainer == null then { } else { inherit (machine) deployContainer; });

  sopsCfg = config.flyApp.sops;
  sopsEnabled = sopsCfg.defaultSopsFile != null || sopsCfg.secrets != { };
  sopsReference = if sopsCfg.defaultSopsFile == null then "" else "${sopsCfg.defaultSopsFile}";
  sopsSecretNames = builtins.attrNames sopsCfg.secrets;

  envNames = value: if builtins.isAttrs value then builtins.attrNames value else [ ];

  plaintextEnv =
    lib.optional (config.flyApp.settings ? env) {
      names = envNames config.flyApp.settings.env;
      where = "settings.env";
    }
    ++ lib.concatLists (
      lib.mapAttrsToList (
        machineName: machine:
        lib.optional (machine.config ? env) {
          names = envNames machine.config.env;
          where = "machines.${machineName}.config.env";
        }
        ++ lib.concatLists (
          lib.mapAttrsToList (
            containerName: container:
            lib.optional (container.config ? env) {
              names = envNames container.config.env;
              where = "machines.${machineName}.containers.${containerName}.config.env";
            }
          ) machine.containers
        )
      ) config.flyApp.machines
    );

  invalidSopsNames = builtins.filter (
    name: builtins.match "[A-Za-z_][A-Za-z0-9_]*" name == null
  ) sopsSecretNames;
  emptySopsKeys = builtins.filter (name: sopsCfg.secrets.${name}.key == "") sopsSecretNames;
  sopsOverlaps = builtins.concatLists (
    map (
      entry:
      map (name: "${name} (${entry.where})") (
        builtins.filter (name: builtins.elem name sopsSecretNames) entry.names
      )
    ) plaintextEnv
  );

  sopsAssertions =
    assert lib.asserts.assertMsg (
      !sopsEnabled || sopsCfg.defaultSopsFile != null
    ) "Fly SOPS declarations require flyApp.sops.defaultSopsFile when secrets are declared.";
    assert lib.asserts.assertMsg (
      !sopsEnabled || sopsCfg.secrets != { }
    ) "Fly SOPS declarations must declare at least one secret.";
    assert lib.asserts.assertMsg (invalidSopsNames == [ ])
      "Fly SOPS secret names must be valid environment variable names: ${lib.concatStringsSep ", " invalidSopsNames}.";
    assert lib.asserts.assertMsg (
      emptySopsKeys == [ ]
    ) "Fly SOPS secrets must declare non-empty keys: ${lib.concatStringsSep ", " emptySopsKeys}.";
    assert lib.asserts.assertMsg (sopsOverlaps == [ ])
      "Fly SOPS secrets must not overlap plaintext environment values: ${lib.concatStringsSep ", " sopsOverlaps}.";
    true;

  spec = {
    name = config.flyApp.name;
    settings = config.flyApp.settings;
    machines = builtins.mapAttrs serializeMachine config.flyApp.machines;
  }
  // lib.optionalAttrs sopsEnabled {
    sops = {
      defaultSopsFile = sopsReference;
      secrets = builtins.mapAttrs (_: secret: secret.key) sopsCfg.secrets;
    };
  };

  specText = builtins.appendContext (builtins.toJSON spec + "\n") (
    if sopsEnabled then builtins.getContext sopsReference else { }
  );
in
{
  options.flyApp = {
    name = lib.mkOption {
      type = lib.types.str;
      description = "Identity of the existing Fly app to configure.";
    };

    settings = lib.mkOption {
      type = lib.types.json;
      default = { };
      description = "Open JSON-compatible Fly app settings.";
    };

    machines = lib.mkOption {
      type = lib.types.attrsOf machineType;
      default = { };
      description = "Machines keyed by stable logical identity.";
    };

    sops = lib.mkOption {
      type = sopsType;
      default = { };
      description = ''
        Opt-in SOPS-encrypted app environment values. A declaration serializes
        only the encrypted file reference and the environment-to-key mapping;
        decryption happens on the deploy runner.
      '';
    };

    spec = lib.mkOption {
      type = lib.types.path;
      readOnly = true;
      description = "Store-safe, secret-free JSON specification for the declared app.";
    };
  };

  config.flyApp.spec =
    assert sopsAssertions;
    specPkgs.writeText "fly-app-spec.json" specText;
}
