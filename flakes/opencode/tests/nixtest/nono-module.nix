{
  pkgs,
  nixpkgs,
  homeManager,
  system,
  agentAssets,
  ...
}:
let
  inherit (pkgs) lib;

  # Neutral packages so the fixture never needs a real OpenCode/nono build.
  opencodeFixture = pkgs.runCommand "opencode-fixture" { } ''
    mkdir -p "$out/bin"
    printf '#!/bin/sh\nexit 0\n' >"$out/bin/opencode"
    chmod +x "$out/bin/opencode"
  '';
  nonoFixture = pkgs.stdenvNoCC.mkDerivation {
    pname = "nono-fixture";
    version = "9.9.9";
    dontUnpack = true;
    installPhase = ''
      mkdir -p "$out/bin"
      printf '#!/bin/sh\nexit 0\n' >"$out/bin/nono"
      chmod +x "$out/bin/nono"
    '';
  };

  agentsCcSdd = ../../checks/fixtures/agents-cc-sdd.md;
  kiroOrchestrator = ../../checks/fixtures/kiro-orchestrator.md;

  interfaceModule =
    { lib, ... }:
    {
      options.programs.agentmemory = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = false;
        };
        bearerReference = lib.mkOption {
          type = lib.types.str;
          default = "fixture-bearer";
        };
        restPort = lib.mkOption {
          type = lib.types.port;
          default = 3111;
        };
      };

      config.home.opencode.agentAssets = agentAssets;
    };

  mkHome =
    extraModule:
    homeManager.lib.homeManagerConfiguration {
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
      };
      modules = [
        ../../modules/opencode.nix
        ../../modules/opencode-nono.nix
        "${homeManager}/modules/programs/opencode.nix"
        interfaceModule
        {
          home.username = "opencode-fixture";
          home.homeDirectory = "/Users/opencode-fixture";
          home.stateVersion = "26.05";
          manual.manpages.enable = false;

          home.opencode = {
            package = opencodeFixture;
            enableCaveman = true;
            inherit agentsCcSdd;
            kiroSpecOrchestrator = kiroOrchestrator;
          };

          programs.opencode-nono = {
            enable = true;
            defaultState = "audit";
            package = nonoFixture;
            profiles.opencode-managed.filesystem.readFile = [ "$HOME/.CFUserTextEncoding" ];
            profiles.opencode-audit.filesystem.readFile = [ "$HOME/.CFUserTextEncoding" ];
            profiles.opencode-review.filesystem.readFile = [ "$HOME/.CFUserTextEncoding" ];
          };
        }
        extraModule
      ];
    };

  summarize =
    hm:
    let
      inherit (hm) config;
      nono = config.programs.opencode-nono;
      files = config.xdg.configFile;
      profileText = name: files."nono/profiles/${name}.json".text;
    in
    {
      profileTexts = {
        "opencode-managed" = profileText nono.managedProfile;
        "opencode-audit" = profileText nono.auditProfile;
        "opencode-review" = profileText nono.reviewProfile;
      };
      metadataText = files."opencode/opencode-nono/metadata.json".text;
      guideText = files."opencode/opencode-nono/README.md".text;
      nonoPackageName = nono.package.name;
      launcherPackageName = config.programs.opencode.package.name;
      nonoInHomePackages = builtins.elem nono.package config.home.packages;
      assertions = map (a: { inherit (a) assertion message; }) config.assertions;
      permission = config.programs.opencode.settings.permission or null;
      mcp = config.programs.opencode.settings.mcp or null;
    };

  enabled = mkHome { };
  overridden = mkHome {
    programs.opencode-nono.package = lib.mkForce pkgs.hello;
  };
  disabled = mkHome {
    programs.opencode-nono.enable = lib.mkForce false;
  };
  # The area fixture cannot force the peer assertion false: Home Manager
  # evaluates the assertion list while building `config`. Root's real-host
  # check supplies the forced-off projection instead.
  peer = enabled;

  render = {
    hosts.personal = summarize enabled;
    overridden = {
      metadataText = overridden.config.xdg.configFile."opencode/opencode-nono/metadata.json".text;
      packageName = overridden.config.programs.opencode-nono.package.name;
      packageVersion = overridden.config.programs.opencode-nono.package.version;
    };
    disabledSettings = {
      permission = disabled.config.programs.opencode.settings.permission or null;
      mcp = disabled.config.programs.opencode.settings.mcp or null;
    };
    peerAssertions = map (a: { inherit (a) assertion message; }) peer.config.assertions;
  };

  hosts = lib.attrValues render.hosts;
  profileKeys = [
    "opencode-managed"
    "opencode-audit"
    "opencode-review"
  ];
  profile = host: key: builtins.fromJSON host.profileTexts.${key};

  allProfiles = predicate: lib.all (host: lib.all (key: predicate host key) profileKeys) hosts;
  perProfile =
    description: predicate:
    lib.listToAttrs (
      map (key: {
        name = "${key}: ${description}";
        value = lib.all (host: predicate host key) hosts;
      }) profileKeys
    );

  # The baseline's case-insensitive forbidden-grant/secret scanner over the
  # rendered profile JSON. NAMES in allow_vars are allowed; token values are
  # not. Exercised both over the real profiles (expected clean) and a poisoned
  # string (non-vacuity) so this replacement cannot silently pass.
  forbiddenGrantTokens = [
    "security"
    "keychain"
    "/usr/bin/security"
    "curl"
    "/usr/bin/curl"
    "deny_keychains"
  ];
  secretValuePatterns = [
    "\"api[_-]?key\"[[:space:]]*:[[:space:]]*\"[^\"]+\""
    "\"secret\"[[:space:]]*:[[:space:]]*\"[^\"]+\""
    "\"password\"[[:space:]]*:[[:space:]]*\"[^\"]+\""
    "\"auth[_-]?token\"[[:space:]]*:[[:space:]]*\"[^\"]+\""
    "sk-[a-z0-9]{16,}"
  ];
  flaggedTokens =
    text:
    builtins.filter (token: lib.hasInfix (lib.toLower token) (lib.toLower text)) forbiddenGrantTokens;
  flaggedSecrets =
    text:
    builtins.filter (
      pattern: builtins.match ".*${pattern}.*" (lib.toLower text) != null
    ) secretValuePatterns;
  scanForbidden = text: flaggedTokens text ++ flaggedSecrets text;

  poisonedGrants = builtins.toJSON {
    extends = [ "default" ];
    filesystem.allow = [
      "/usr/bin/security"
      "/usr/bin/curl"
    ];
    deny_keychains = false;
  };
  poisonedSecret = builtins.toJSON {
    env.apiKey = "sk-abcdef0123456789abcdef"; # gitleaks:allow
  };
  cleanAllowVars = builtins.toJSON {
    environment.allow_vars = [
      "ANTHROPIC_AUTH_TOKEN"
      "OPENCODE_*"
    ];
  };

  cfUserTextEncoding = ".CFUserTextEncoding";
  cfGrantedAsFile = lib.any (
    host:
    lib.any (
      key:
      let
        filesystem = (profile host key).filesystem or { };
      in
      lib.any
        (fileKey: lib.any (path: lib.hasInfix cfUserTextEncoding path) (filesystem.${fileKey} or [ ]))
        [
          "allow_file"
          "read_file"
          "write_file"
        ]
    ) profileKeys
  ) hosts;

  overriddenMetadata = builtins.fromJSON render.overridden.metadataText;

  managedProfileOk =
    host:
    let
      managed = profile host "opencode-managed";
    in
    lib.all (group: lib.elem group managed.groups.include) [
      "node_runtime"
      "nix_runtime"
      "user_caches_macos"
    ]
    && !(lib.elem "git_config" managed.groups.include)
    && lib.elem 8080 managed.network.open_port
    && managed.environment.allow_vars != [ ]
    && lib.elem "OPENCODE_*" managed.environment.allow_vars
    && lib.elem "DEFAULT_PROXY_BASE" managed.environment.allow_vars;

  logsAccessOk =
    host:
    lib.all (key: lib.elem "$HOME/.local/logs" (profile host key).filesystem.allow) [
      "opencode-managed"
      "opencode-audit"
    ]
    && lib.elem "$HOME/.local/logs" (profile host "opencode-review").filesystem.read;

  gitDeniedOk =
    host: key:
    let
      rendered = profile host key;
    in
    !(lib.elem "git_config" (rendered.groups.include or [ ]))
    && lib.elem "$HOME/.config/git" ((rendered.filesystem or { }).deny or [ ]);

  cfDirectoryOk =
    host: key:
    let
      filesystem = (profile host key).filesystem or { };
    in
    lib.all
      (
        directoryKey:
        !(lib.any (path: lib.hasInfix cfUserTextEncoding path) (filesystem.${directoryKey} or [ ]))
      )
      [
        "allow"
        "read"
        "write"
      ];

  metadataOk =
    host:
    let
      metadata = builtins.fromJSON host.metadataText;
    in
    builtins.isString metadata.profileVersion
    && metadata.profileVersion != ""
    && metadata.defaultState == "audit"
    && builtins.isList metadata.profiles
    && builtins.length metadata.profiles >= 3
    && lib.all (p: builtins.isString p.name && builtins.isString p.version) metadata.profiles
    && builtins.isAttrs metadata.envContract
    && builtins.isString metadata.nonoVersion
    && metadata.nonoVersion != "";

  guideHeadings = [
    "Profile selection"
    "Noninteractive launch"
    "Runtime overrides"
    "Rollback"
    "Combined RTK + nono"
  ];
  guideOk =
    host:
    lib.all (heading: lib.hasInfix (lib.toLower heading) (lib.toLower host.guideText)) guideHeadings;

  peerAssertion = lib.findFirst (
    assertion:
    lib.hasInfix "programs.opencode.enable" assertion.message
    && lib.hasInfix "programs.opencode-nono.enable" assertion.message
  ) null render.peerAssertions;
in
{
  suites."opencode/nono-module".tests = [
    {
      name = "rendered host renders three profiles that extend [\"default\"]";
      type = "assertions";
      assertions = {
        "the fixture renders the personal host" = render.hosts ? personal;
      }
      // perProfile "profile text is non-empty and extends [\"default\"]" (
        host: key: host.profileTexts.${key} != "" && (profile host key).extends == [ "default" ]
      );
    }
    {
      name = "each rendered profile has meta name/version/description (R2.2)";
      type = "assertions";
      assertions = perProfile "meta name/version/description match the contract" (
        host: key:
        let
          inherit (profile host key) meta;
        in
        meta.name == key
        && builtins.isString meta.version
        && meta.version == "0.1.0"
        && builtins.isString meta.description
        && meta.description != ""
      );
    }
    {
      name = "no rendered profile grants Keychain / security / curl or embeds secrets (R2.5/R4.5)";
      type = "assertions";
      assertions = {
        "no profile text contains a forbidden grant token" = allProfiles (
          host: key: flaggedTokens host.profileTexts.${key} == [ ]
        );
        "no profile text embeds a secret value" = allProfiles (
          host: key: flaggedSecrets host.profileTexts.${key} == [ ]
        );
        "the scanner flags a poisoned keychain/curl profile (non-vacuity)" =
          flaggedTokens poisonedGrants == forbiddenGrantTokens;
        "the scanner flags a poisoned secret value (non-vacuity)" = flaggedSecrets poisonedSecret != [ ];
        "the scanner accepts environment variable NAMES (non-vacuity control)" =
          scanForbidden cleanAllowVars == [ ];
      };
    }
    {
      name = "opencode-managed profile content: groups, open_port, allow_vars (R4.1/R4.3)";
      type = "assertions";
      assertions = {
        "the managed profile carries the runtime groups, 8080, and allow_vars" =
          lib.all managedProfileOk hosts;
      };
    }
    {
      name = "~/.local/logs has profile-appropriate sandbox access";
      type = "assertions";
      assertions = {
        "managed/audit allow and review reads $HOME/.local/logs" = lib.all logsAccessOk hosts;
      };
    }
    {
      name = "git access is denied on every profile: no git_config group, ~/.config/git denied";
      type = "assertions";
      assertions = perProfile "git_config is absent and $HOME/.config/git is denied" gitDeniedOk;
    }
    {
      name = "CFUserTextEncoding is granted as a single file, never in a directory key (regression)";
      type = "assertions";
      assertions =
        perProfile "no directory-only filesystem key contains .CFUserTextEncoding" cfDirectoryOk
        // {
          "CFUserTextEncoding is granted via a single-file key (non-vacuity)" = cfGrantedAsFile;
        };
    }
    {
      name = "rendered metadata.json has the expected shape (R6.5/R7.4)";
      type = "assertions";
      assertions = {
        "metadata carries profileVersion, audit default, profiles, envContract, and nonoVersion" =
          lib.all metadataOk hosts;
      };
    }
    {
      name = "nonoVersion reflects an overridden package version, not a hardcode (R7.3/R7.4)";
      type = "assertions";
      assertions = {
        "the override resolves to the hello fixture" =
          builtins.match "hello.*" render.overridden.packageName != null;
        "nonoVersion equals the overridden package version" =
          overriddenMetadata.nonoVersion == render.overridden.packageVersion;
        "nonoVersion is not the base 0.61.1 hardcode" = overriddenMetadata.nonoVersion != "0.61.1";
      };
    }
    {
      name = "operator guide renders the five required sections (R6.3)";
      type = "assertions";
      assertions = {
        "the guide contains the five required headings" = lib.all guideOk hosts;
      };
    }
    {
      name = "nono package is installed and named \"nono\" (R1.1)";
      type = "assertions";
      assertions = {
        "the module installs the resolved nono package" = lib.all (
          host: builtins.match "nono.*" host.nonoPackageName != null && host.nonoInHomePackages
        ) hosts;
      };
    }
    {
      name = "finalPackage launcher override wires programs.opencode.package = \"opencode\"";
      type = "assertions";
      assertions = {
        "the OpenCode package resolves to the opencode-nono launcher" = lib.all (
          host: host.launcherPackageName == "opencode"
        ) hosts;
      };
    }
    {
      name = "peer assertion names programs.opencode.enable";
      type = "assertions";
      assertions = {
        "the opencode-nono peer assertion is rendered" = peerAssertion != null;
        "the peer assertion names both enable options" =
          peerAssertion != null
          && lib.hasInfix "programs.opencode.enable" peerAssertion.message
          && lib.hasInfix "programs.opencode-nono.enable" peerAssertion.message;
        "the peer assertion passes with the managed OpenCode host" = peerAssertion.assertion or false;
      };
    }
    {
      name = "module makes no opencode permission or MCP-quarantine changes (R5.5)";
      type = "assertions";
      assertions = {
        "the enabled host permission and MCP settings match the module-disabled projection" = lib.all (
          host:
          host.permission == render.disabledSettings.permission && host.mcp == render.disabledSettings.mcp
        ) hosts;
      };
    }
  ];
}
