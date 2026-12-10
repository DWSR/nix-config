# Root-owned Linux builder Nixtest cases (spec nixtest-root-contracts, task
# 2.1; Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The module receives the actual `linux-builder` NixOS configuration and the
# actual personal Darwin configuration (already extended with the fixed
# host-key pin) plus the same host-extension functions the legacy combined
# check uses. Negative cases extend those real hosts with fixed fixture
# modules, so a synthetic host cannot stand in for the production subject.
# The values are lazy: only the case being forced evaluates its fixture.
{
  lib,
  builder,
  personal,
  withBuilderFixture,
  withPersonalFixture,
  src,
  ...
}:
let
  records = import ./fixtures/linux-builder/records.nix;

  inherit (records)
    darwinEndpoint
    linuxEndpoint
    linuxSystem
    linuxClientKeyPath
    darwinClientKeyPath
    darwinHostKeyBase64
    fixtureHostKeyBase64
    darwinRecord
    linuxRecord
    ;

  # `builtins.split` searches (unlike `builtins.match`, which anchors the whole
  # string), so it preserves the baseline's regex-search semantics.
  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  secretViolations =
    text:
    let
      privateKeyBegin = search "-----BEGIN [A-Z ]*PRIVATE KEY-----" text;
      privateKeyMaterial = lib.hasInfix records.poisonedPrivateKeyMaterial text;
      oauthToken = search "(^|[^A-Za-z0-9_-])tskey-[A-Za-z0-9_-]{8,}" text;
      oauthSentinel = lib.hasInfix records.poisonedOauthSecret text;
      ageKey = search "AGE-SECRET-KEY-1[0-9A-Za-z]{20,}" text;
    in
    lib.optional (privateKeyBegin || privateKeyMaterial) "private-key"
    ++ lib.optional (oauthToken || oauthSentinel) "oauth"
    ++ lib.optional ageKey "age-key";

  firstFailure = failures: if failures == [ ] then null else builtins.head failures;

  # Positive control shared by the builder platform cases: the portable host
  # must evaluate as native aarch64-linux with no extra execution platform.
  builderNativePolicy = cfg: {
    accepted =
      cfg.nixpkgs.hostPlatform.system == "aarch64-linux" && cfg.nix.settings.extra-platforms == [ ];
    hostPlatform = cfg.nixpkgs.hostPlatform.system;
    extraPlatforms = cfg.nix.settings.extra-platforms;
  };

  builderBaseObserved =
    cfg:
    let
      policy = builderNativePolicy cfg;
    in
    {
      inherit (policy) hostPlatform extraPlatforms;
      nativeBuilderPlatform = policy.accepted;
      nixEnabled = cfg.nix.enable;
      hasNixCommand = builtins.elem "nix-command" cfg.nix.settings.experimental-features;
      hasFlakes = builtins.elem "flakes" cfg.nix.settings.experimental-features;
      maxJobs = cfg.nix.settings.max-jobs;
      buildUsersGroup = cfg.nix.settings.build-users-group;
      trustedUsers = cfg.nix.settings.trusted-users;
      wheelNeedsPassword = cfg.security.sudo.wheelNeedsPassword;
      hostName = cfg.networking.hostName;
      builderUser = {
        inherit (cfg.users.users.builder)
          isNormalUser
          isSystemUser
          group
          createHome
          ;
        extraGroups = cfg.users.users.builder.extraGroups or [ ];
      };
    };

  builderLimaObserved = cfg: {
    enabled = cfg.services.lima.enable;
    initServiceExists = cfg.systemd.services ? lima-init;
    guestAgentWantedByMultiUser = builtins.elem "multi-user.target" (
      cfg.systemd.services.lima-guestagent.wantedBy or [ ]
    );
  };

  builderBootObserved = cfg: {
    bootFilesystem = {
      inherit (cfg.fileSystems."/boot") device fsType;
    };
    grubConfigurationLimit = cfg.boot.loader.grub.configurationLimit;
  };

  builderSshObserved =
    cfg:
    let
      ssh = cfg.services.openssh;
      authorized = cfg.sops.secrets."builder-authorized-keys";
      hostKey = cfg.sops.secrets."builder-ssh-host-key";
      oauth = cfg.sops.secrets."builder-tailscale-oauth-secret";
      installer = cfg.systemd.services.sops-install-secrets;
      materializer = cfg.systemd.services.builder-authorized-keys;
      sshd = cfg.systemd.services.sshd;
      sshdKeygen = cfg.systemd.services.sshd-keygen;
      preStart = installer.preStart or "";
      materializerScript = materializer.script;
    in
    {
      ssh = {
        inherit (ssh) enable openFirewall hostKeys;
        allowGroups = ssh.settings.AllowGroups or [ ];
        allowUsers = ssh.settings.AllowUsers or null;
        permitRootLogin = ssh.settings.PermitRootLogin or null;
        passwordAuthentication = ssh.settings.PasswordAuthentication or null;
        kbdInteractiveAuthentication = ssh.settings.KbdInteractiveAuthentication or null;
      };
      firewall = {
        globalAllowsSsh = builtins.elem 22 cfg.networking.firewall.allowedTCPPorts;
        limaAllowsSsh = builtins.elem 22 cfg.networking.firewall.interfaces.eth0.allowedTCPPorts;
        limaPredictableAllowsSsh = builtins.elem 22 cfg.networking.firewall.interfaces.enp0s1.allowedTCPPorts;
        tailscaleInterface = cfg.services.tailscale.interfaceName;
        tailscaleAllowsSsh =
          builtins.elem 22
            cfg.networking.firewall.interfaces.${cfg.services.tailscale.interfaceName}.allowedTCPPorts;
      };
      authorizedKeys = {
        inherit (authorized) path owner mode;
        sopsFileIsBuilderStore = lib.hasSuffix "linux-builder.yaml" (toString authorized.sopsFile);
        sopsFileHasContext = builtins.getContext "${authorized.sopsFile}" != { };
      };
      hostKey = {
        inherit (hostKey) path owner mode;
        sopsFileIsBuilderStore = lib.hasSuffix "linux-builder.yaml" (toString hostKey.sopsFile);
      };
      tailscaleOauth = {
        inherit (oauth) path owner mode;
      };
      sopsActivation = {
        enabled = cfg.sops.useSystemdActivation;
        installerServiceExists = cfg.systemd.services ? sops-install-secrets;
        installerWantedBySysinit = builtins.elem "sysinit.target" (installer.wantedBy or [ ]);
        preStartRequiresStore = search "required encrypted SOPS store is missing or empty" preStart;
        preStartRequiresAgeKey = search "required SOPS age key is missing" preStart;
        preStartNamesStoreSource = search "secrets/linux-builder.yaml" preStart;
        preStartNamesAgeKey = search "/var/lib/sops-nix/key.txt" preStart;
      };
      materializer = {
        type = materializer.serviceConfig.Type;
        afterSops = builtins.elem "sops-install-secrets.service" materializer.after;
        requiresSops = builtins.elem "sops-install-secrets.service" materializer.requires;
        beforeSshd = builtins.elem "sshd.service" materializer.before;
        scriptAuthorizedKeys = search "authorized_keys" materializerScript;
        scriptInstallMode = search "install -m 0600" materializerScript;
        scriptSecretPath = search "builder-authorized-keys" materializerScript;
      };
      sshd = {
        requiresMaterializer = builtins.elem "builder-authorized-keys.service" sshd.requires;
        afterMaterializer = builtins.elem "builder-authorized-keys.service" sshd.after;
      };
      sshdKeygen = {
        requiresSops = builtins.elem "sops-install-secrets.service" sshdKeygen.requires;
        afterSops = builtins.elem "sops-install-secrets.service" sshdKeygen.after;
      };
    };

  builderMaintenanceObserved =
    cfg:
    let
      auth = cfg.systemd.services.builder-tailscale-auth;
      authScript = auth.script;
      source = builtins.readFile (src + "/configurations/linux-builder/default.nix");
    in
    {
      tailscale = {
        inherit (cfg.services.tailscale) enable openFirewall authKeyFile;
      };
      authService = {
        afterSops = builtins.elem "sops-install-secrets.service" auth.after;
        requiresSops = builtins.elem "sops-install-secrets.service" auth.requires;
        afterTailscaled = builtins.elem "tailscaled.service" auth.after;
        requiresTailscaled = builtins.elem "tailscaled.service" auth.requires;
        type = auth.serviceConfig.Type;
        timeoutStartSec = auth.serviceConfig.TimeoutStartSec;
        scriptUp = search "tailscale up" authScript;
        scriptAuthKey = lib.hasInfix "--auth-key=" authScript;
        scriptEphemeral = lib.hasInfix "?ephemeral=true&preauthorized=true" authScript;
        scriptTag = lib.hasInfix "--advertise-tags=tag:nix-remote-builder" authScript;
        scriptHostname = lib.hasInfix "--hostname=linux-builder" authScript;
        scriptNoClientId = !(search "builder-tailscale-oauth-client-id" authScript);
      };
      gc = {
        inherit (cfg.nix.gc) automatic dates options;
      };
      optimisation = {
        inherit (cfg.nix.optimise) automatic dates;
      };
      hasLimaVM = cfg.virtualisation ? limaVM;
      hasLimaMacGuest = cfg.virtualisation ? limaMacGuest;
      source = {
        hasLimactl = search "limactl" source;
        hasReadFile = search "builtins\\.readFile" source;
        hasAuthorizedKeysKeys = search "authorizedKeys\\.keys" source;
      };
    };

  builderOauthObserved =
    cfg:
    let
      secret = cfg.sops.secrets."builder-tailscale-oauth-secret";
      storeText = builtins.readFile secret.sopsFile;
      declaration = builtins.toJSON secret;
    in
    {
      inherit (secret) path mode owner;
      sopsFileIsBuilderStore = lib.hasSuffix "linux-builder.yaml" (toString secret.sopsFile);
      violations = secretViolations (storeText + "\n" + declaration);
      storeHasInjectedOauth =
        lib.hasInfix records.poisonedOauthSecret storeText
        || search "(^|[^A-Za-z0-9_-])tskey-[A-Za-z0-9_-]{8,}" storeText;
    };

  personalObserved =
    cfg:
    let
      buildersValue = cfg.nix.settings.builders;
      buildersFile = cfg.nix-config.linuxBuilder.buildersFile;
      buildersText =
        if lib.hasPrefix "@" buildersValue then
          let
            buildersPath = lib.removePrefix "@" buildersValue;
          in
          if buildersPath == toString buildersFile then buildersFile.text else builtins.readFile buildersPath
        else
          buildersValue;
      linuxSecretDeclaration = cfg.sops.secrets."linux-builder-client-key";
      darwinSecretDeclaration = cfg.sops.secrets."mac-builder-ssh-private-key";
      secretSummary = builtins.mapAttrs (_: secret: {
        inherit (secret)
          path
          key
          mode
          owner
          group
          ;
        sopsFile = toString secret.sopsFile;
      }) cfg.sops.secrets;
      linuxSecret = {
        inherit (linuxSecretDeclaration)
          path
          key
          mode
          owner
          group
          ;
        sopsFile = toString linuxSecretDeclaration.sopsFile;
      };
      darwinSecret = {
        inherit (darwinSecretDeclaration) path mode owner;
        sopsFile = toString darwinSecretDeclaration.sopsFile;
      };
      linuxSopsFileText = builtins.readFile linuxSecretDeclaration.sopsFile;
      darwinSopsFileText = builtins.readFile darwinSecretDeclaration.sopsFile;
      settingsJson = builtins.toJSON cfg.nix.settings;
      secretJson = builtins.toJSON secretSummary;
      recordsList = builtins.filter (line: line != "") (lib.splitString "\n" buildersText);
      fields = map (line: lib.splitString " " line) recordsList;
      field =
        record: index:
        if builtins.length fields > record && builtins.length (builtins.elemAt fields record) > index then
          builtins.elemAt (builtins.elemAt fields record) index
        else
          null;
      recordCount = builtins.length fields;
      darwin = {
        count = if recordCount > 0 then builtins.length (builtins.elemAt fields 0) else 0;
        endpoint = field 0 0;
        system = field 0 1;
        clientKey = field 0 2;
        jobs = field 0 3;
        speedFactor = field 0 4;
        firstPlaceholder = field 0 5;
        secondPlaceholder = field 0 6;
        hostKey = field 0 7;
      };
      linux = {
        count = if recordCount > 1 then builtins.length (builtins.elemAt fields 1) else 0;
        endpoint = field 1 0;
        system = field 1 1;
        clientKey = field 1 2;
        jobs = field 1 3;
        speedFactor = field 1 4;
        firstPlaceholder = field 1 5;
        secondPlaceholder = field 1 6;
        hostKey = field 1 7;
      };
      violations = secretViolations (
        lib.concatStringsSep "\n" [
          buildersValue
          (toString buildersFile)
          buildersText
          settingsJson
          secretJson
          linuxSopsFileText
          darwinSopsFileText
        ]
      );
      oauthSecretNames = builtins.filter (name: builtins.match ".*(tailscale|oauth).*" name != null) (
        builtins.attrNames cfg.sops.secrets
      );
      maxJobs = cfg.nix.settings.max-jobs;
      distributedBuilds = cfg.nix.distributedBuilds;
      extraSubstituters = cfg.nix.settings.extra-substituters;
      defaultSopsFile = toString cfg.sops.defaultSopsFile;
      darwinFailures =
        lib.optional (darwin.count != 8) "darwin-field-count"
        ++ lib.optional (darwin.endpoint != darwinEndpoint) "darwin-endpoint"
        ++ lib.optional (darwin.system != "aarch64-darwin") "darwin-system"
        ++ lib.optional (darwin.clientKey != darwinClientKeyPath) "darwin-client-key"
        ++ lib.optional (darwin.jobs != "8") "darwin-jobs"
        ++ lib.optional (darwin.speedFactor != "1") "darwin-speed-factor"
        ++ lib.optional (
          darwin.firstPlaceholder != "-" || darwin.secondPlaceholder != "-"
        ) "darwin-placeholder"
        ++ lib.optional (darwin.hostKey != darwinHostKeyBase64) "darwin-host-key";
      linuxFailures =
        lib.optional (linux.count != 8) "linux-field-count"
        ++ lib.optional (linux.endpoint != linuxEndpoint) "linux-endpoint"
        ++ lib.optional (linux.system != linuxSystem) "linux-system"
        ++ lib.optional (linux.clientKey != linuxClientKeyPath) "linux-client-key"
        ++ lib.optional (linux.jobs != "4") "linux-jobs"
        ++ lib.optional (linux.speedFactor != "1") "linux-speed-factor"
        ++ lib.optional (
          linux.firstPlaceholder != "-" || linux.secondPlaceholder != "-"
        ) "linux-placeholder"
        ++ lib.optional (linux.hostKey != fixtureHostKeyBase64) "linux-host-key";
      failures =
        lib.optional (violations != [ ]) "secret-material"
        ++ (if recordCount != 2 then [ "machine-record-count" ] else darwinFailures ++ linuxFailures)
        ++ lib.optional (cfg.nix.settings.max-jobs != 0) "max-jobs"
        ++ lib.optional cfg.nix.distributedBuilds "distributed-builds"
        ++ lib.optional (!cfg.nix.settings.builders-use-substitutes) "builders-use-substitutes"
        ++ lib.optional (cfg.nix.settings.substituters != [ "https://cache.nixos.org/" ]) "substituters"
        ++ lib.optional (
          cfg.nix.settings.trusted-public-keys
          != [ "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY=" ]
        ) "trusted-public-keys"
        ++ lib.optional (
          cfg.nix.settings.extra-substituters != [ "https://nix-community.cachix.org" ]
        ) "extra-substituters"
        ++ lib.optional (
          cfg.nix.settings.extra-trusted-public-keys
          != [ "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs=" ]
        ) "extra-trusted-public-keys"
        ++ lib.optional (
          builtins.match "@(/nix/store/[a-z0-9]+-nix-builders)" buildersValue == null
        ) "builders-reference"
        ++ lib.optional (buildersValue != "@${toString buildersFile}") "builders-file-match"
        ++ lib.optional (!(lib.hasPrefix "/nix/store/" (toString buildersFile))) "builders-file-store"
        ++ lib.optional (
          linuxSecret.path != linuxClientKeyPath
          || linuxSecret.key != "linux-builder-client-key"
          || linuxSecret.mode != "0400"
          || linuxSecret.owner != "root"
          || linuxSecret.group != "staff"
        ) "linux-secret-declaration"
        ++ lib.optional (
          !(lib.hasSuffix "Brandons-MacBook-Pro.yaml" (toString linuxSecret.sopsFile))
        ) "linux-secret-store"
        ++ lib.optional (
          builtins.baseNameOf (toString linuxSecret.sopsFile)
          != builtins.baseNameOf (toString darwinSecret.sopsFile)
        ) "personal-secret-store-match"
        ++ lib.optional (
          darwinSecret.path != darwinClientKeyPath
          || darwinSecret.mode != "0400"
          || darwinSecret.owner != "root"
        ) "darwin-secret-declaration"
        ++ lib.optional (
          !(lib.hasSuffix "/secrets/Brandons-MacBook-Pro.yaml" (toString cfg.sops.defaultSopsFile))
        ) "default-sops-file"
        ++ lib.optional (oauthSecretNames != [ ]) "oauth-secret"
        ++ lib.optional (search "(builder-tailscale-oauth-secret|builder-authorized-keys)" (
          lib.concatStringsSep "\n" [
            buildersText
            settingsJson
            secretJson
          ]
        )) "builder-secret-reference";
    in
    {
      failure = firstFailure failures;
      inherit
        failures
        recordCount
        darwin
        linux
        violations
        linuxSecret
        darwinSecret
        oauthSecretNames
        maxJobs
        distributedBuilds
        extraSubstituters
        defaultSopsFile
        buildersText
        buildersValue
        ;
      buildersFile = toString buildersFile;
      inherit (cfg.nix.settings)
        builders-use-substitutes
        substituters
        trusted-public-keys
        extra-substituters
        extra-trusted-public-keys
        ;
    };

  # One Nixtest unit case. `actual` and `expected` serialize to JSON, so all
  # values are plain data.
  unit = name: expected: actual: {
    inherit name expected actual;
    type = "unit";
  };

  # Case over a fixed fixture: `witness` extracts the value the fixture really
  # changed, and `expectedFailure` is the first policy rejection the baseline
  # requires.
  personalNegative =
    {
      name,
      fixture,
      witness,
      expectedFailure,
      expectedWitness,
    }:
    let
      observed = personalObserved (withPersonalFixture fixture);
    in
    unit name
      {
        failure = expectedFailure;
        witness = expectedWitness;
      }
      {
        inherit (observed) failure;
        witness = witness observed;
      };

  # README source case: missing literal fragments and failing regex controls.
  sourceCase =
    name: text: needles: checks:
    unit name
      {
        missing = [ ];
        failing = [ ];
      }
      {
        missing = builtins.filter (needle: !(lib.hasInfix needle text)) needles;
        failing = map (check: check.label) (
          builtins.filter (check: !(search check.pattern check.text)) checks
        );
      };

  readme = builtins.readFile (src + "/secrets/README.md");
  design = builtins.readFile (
    src + "/.kiro/specs/create-a-linux-nix-remote-builder-instance/design.md"
  );
  builderSyncScript = builtins.readFile (
    src + "/flakes/builders/scripts/linux-builder-sync-from-1password.nix"
  );

  readmeLines = lib.splitString "\n" readme;
  headingIndex = lib.findFirst (
    index: lib.hasPrefix "## Linux builder host store" (builtins.elemAt readmeLines index)
  ) null (lib.range 0 (builtins.length readmeLines - 1));
  sectionLines = lib.drop (headingIndex + 1) readmeLines;
  sectionEnd = lib.findFirst (
    index: lib.hasPrefix "## " (builtins.elemAt sectionLines index)
  ) (builtins.length sectionLines) (lib.range 0 (builtins.length sectionLines - 1));
  section =
    if headingIndex == null then
      throw "secrets/README.md must contain a '## Linux builder host store' section"
    else
      lib.concatStringsSep "\n" (lib.take sectionEnd sectionLines);
  sectionLower = lib.toLower section;

  invocationMatch = builtins.match ''.*nix shell --impure --expr '([^']*)'[[:space:]]*\\[[:space:]]*[[:space:]]*-c ([^[:space:]]+).*'' section;
  invocation =
    if invocationMatch == null then
      throw "the Linux builder runbook must document the sync command as a `nix shell --impure --expr` invocation ending in `-c <program>`"
    else
      {
        expression = builtins.elemAt invocationMatch 0;
        program = builtins.elemAt invocationMatch 1;
        hasContinuation = lib.hasInfix "' \\" section;
      };
in
{
  suites."root/linux-builder".tests = [
    (unit "linux-builder is a native, standalone NixOS remote builder" {
      hostPlatform = "aarch64-linux";
      extraPlatforms = [ ];
      nativeBuilderPlatform = true;
      nixEnabled = true;
      hasNixCommand = true;
      hasFlakes = true;
      maxJobs = 4;
      buildUsersGroup = "nixbld";
      trustedUsers = [ "builder" ];
      wheelNeedsPassword = false;
      hostName = "linux-builder";
      builderUser = {
        isNormalUser = true;
        isSystemUser = false;
        group = "builder";
        createHome = true;
        extraGroups = [ ];
      };
    } (builderBaseObserved builder))
    (unit "linux-builder keeps Lima initialization and guest-agent services enabled" {
      enabled = true;
      initServiceExists = true;
      guestAgentWantedByMultiUser = true;
    } (builderLimaObserved builder))
    (
      let
        observed = builderNativePolicy (
          withBuilderFixture (
            import ../../linux-nix-remote-builder/fixtures/builder-capability.nix {
              hostPlatform = "x86_64-linux";
            }
          )
        );
      in
      unit "a wrong builder platform is rejected"
        {
          hostPlatform = "x86_64-linux";
          nativeBuilderPlatform = false;
        }
        {
          inherit (observed) hostPlatform;
          nativeBuilderPlatform = observed.accepted;
        }
    )
    (
      let
        observed = builderNativePolicy (
          withBuilderFixture (
            import ../../linux-nix-remote-builder/fixtures/builder-capability.nix {
              extraPlatforms = [ "x86_64-linux" ];
            }
          )
        );
      in
      unit "an extra builder execution platform is rejected"
        {
          extraPlatforms = [ "x86_64-linux" ];
          nativeBuilderPlatform = false;
        }
        {
          inherit (observed) extraPlatforms;
          nativeBuilderPlatform = observed.accepted;
        }
    )
    (unit "Lima EFI system partition stays mounted for future system switches" {
      bootFilesystem = {
        device = "/dev/disk/by-label/ESP";
        fsType = "vfat";
      };
      grubConfigurationLimit = 2;
    } (builderBootObserved builder))
    (unit "SSH authorization and host identity are delivered outside the Nix store" {
      ssh = {
        enable = true;
        openFirewall = false;
        hostKeys = [
          {
            path = "/run/secrets/builder-ssh-host-key";
            type = "ed25519";
          }
        ];
        allowGroups = [
          "builder"
          "wheel"
        ];
        allowUsers = null;
        permitRootLogin = "no";
        passwordAuthentication = false;
        kbdInteractiveAuthentication = false;
      };
      firewall = {
        globalAllowsSsh = false;
        limaAllowsSsh = true;
        limaPredictableAllowsSsh = true;
        tailscaleInterface = "tailscale0";
        tailscaleAllowsSsh = true;
      };
      authorizedKeys = {
        path = "/run/secrets/builder-authorized-keys";
        sopsFileIsBuilderStore = true;
        sopsFileHasContext = true;
        owner = "root";
        mode = "0400";
      };
      hostKey = {
        path = "/run/secrets/builder-ssh-host-key";
        sopsFileIsBuilderStore = true;
        owner = "root";
        mode = "0400";
      };
      tailscaleOauth = {
        path = "/run/secrets/builder-tailscale-oauth-secret";
        owner = "root";
        mode = "0400";
      };
      sopsActivation = {
        enabled = true;
        installerServiceExists = true;
        installerWantedBySysinit = true;
        preStartRequiresStore = true;
        preStartRequiresAgeKey = true;
        preStartNamesStoreSource = true;
        preStartNamesAgeKey = true;
      };
      materializer = {
        type = "oneshot";
        afterSops = true;
        requiresSops = true;
        beforeSshd = true;
        scriptAuthorizedKeys = true;
        scriptInstallMode = true;
        scriptSecretPath = true;
      };
      sshd = {
        requiresMaterializer = true;
        afterMaterializer = true;
      };
      sshdKeygen = {
        requiresSops = true;
        afterSops = true;
      };
    } (builderSshObserved builder))
    (unit "Tailscale and Nix maintenance stay independent of host-side Lima lifecycle" {
      tailscale = {
        enable = true;
        openFirewall = true;
        authKeyFile = null;
      };
      authService = {
        afterSops = true;
        requiresSops = true;
        afterTailscaled = true;
        requiresTailscaled = true;
        type = "oneshot";
        timeoutStartSec = "0";
        scriptUp = true;
        scriptAuthKey = true;
        scriptEphemeral = true;
        scriptTag = true;
        scriptHostname = true;
        scriptNoClientId = true;
      };
      gc = {
        automatic = true;
        dates = [ "daily" ];
        options = "--delete-older-than 7d";
      };
      optimisation = {
        automatic = true;
        dates = [ "daily" ];
      };
      hasLimaVM = false;
      hasLimaMacGuest = false;
      source = {
        hasLimactl = false;
        hasReadFile = false;
        hasAuthorizedKeysKeys = false;
      };
    } (builderMaintenanceObserved builder))
    (
      let
        observed = personalObserved personal;
      in
      unit "personal host renders both machine records with the dedicated SOPS key and unchanged policy"
        {
          failure = null;
          failures = [ ];
          buildersText = "${darwinRecord}\n${linuxRecord}\n";
          recordCount = 2;
          linuxSecret = {
            path = linuxClientKeyPath;
            key = "linux-builder-client-key";
            mode = "0400";
            owner = "root";
            group = "staff";
            sopsFile = observed.linuxSecret.sopsFile;
          };
          darwinSecret = {
            path = darwinClientKeyPath;
            mode = "0400";
            owner = "root";
            sopsFile = observed.darwinSecret.sopsFile;
          };
          oauthSecretNames = [ ];
          maxJobs = 0;
          distributedBuilds = false;
          extraSubstituters = [ "https://nix-community.cachix.org" ];
          violations = [ ];
        }
        {
          inherit (observed)
            failure
            failures
            buildersText
            recordCount
            linuxSecret
            darwinSecret
            oauthSecretNames
            maxJobs
            distributedBuilds
            extraSubstituters
            violations
            ;
        }
    )
    (personalNegative {
      name = "personal policy rejects a missing Linux machine record";
      fixture = import ./fixtures/linux-builder/personal-missing-linux-record.nix;
      witness = observed: observed.recordCount;
      expectedFailure = "machine-record-count";
      expectedWitness = 1;
    })
    (personalNegative {
      name = "personal policy rejects a Linux client key outside the runtime SOPS path";
      fixture = import ./fixtures/linux-builder/personal-wrong-client-key.nix;
      witness = observed: observed.linux.clientKey;
      expectedFailure = "linux-client-key";
      expectedWitness = "/tmp/linux-builder-client-key";
    })
    (personalNegative {
      name = "personal policy rejects a Linux machine entry on an unsupported system";
      fixture = import ../../linux-nix-remote-builder/fixtures/personal-client-dispatch.nix {
        system = "aarch64-darwin";
      };
      witness = observed: observed.linux.system;
      expectedFailure = "linux-system";
      expectedWitness = "aarch64-darwin";
    })
    (personalNegative {
      name = "personal policy rejects an altered Darwin machine record";
      fixture = import ./fixtures/linux-builder/personal-altered-darwin-record.nix;
      witness = observed: observed.darwin.system;
      expectedFailure = "darwin-system";
      expectedWitness = "aarch64-linux";
    })
    (personalNegative {
      name = "personal policy rejects a nonzero local job limit";
      fixture = import ./fixtures/linux-builder/personal-nonzero-max-jobs.nix;
      witness = observed: observed.maxJobs;
      expectedFailure = "max-jobs";
      expectedWitness = 2;
    })
    (personalNegative {
      name = "personal policy rejects enabling global distributed builds";
      fixture = import ./fixtures/linux-builder/personal-distributed-builds.nix;
      witness = observed: observed.distributedBuilds;
      expectedFailure = "distributed-builds";
      expectedWitness = true;
    })
    (personalNegative {
      name = "personal policy rejects a changed cache policy";
      fixture = import ./fixtures/linux-builder/personal-changed-cache.nix;
      witness = observed: observed.extraSubstituters;
      expectedFailure = "extra-substituters";
      expectedWitness = [ "https://attic.private.example" ];
    })
    (personalNegative {
      name = "personal policy detects an injected private key in generated machine data";
      fixture = import ./fixtures/linux-builder/personal-injected-private-key.nix;
      witness = observed: observed.violations;
      expectedFailure = "secret-material";
      expectedWitness = [ "private-key" ];
    })
    (personalNegative {
      name = "personal policy detects an injected OAuth value in generated machine data";
      fixture = import ./fixtures/linux-builder/personal-injected-oauth.nix;
      witness = observed: observed.violations;
      expectedFailure = "secret-material";
      expectedWitness = [ "oauth" ];
    })
    (personalNegative {
      name = "personal policy detects a private key placed in the client-key Nix store";
      fixture = import ./fixtures/linux-builder/personal-client-key-store.nix;
      witness = observed: observed.violations;
      expectedFailure = "secret-material";
      expectedWitness = [ "private-key" ];
    })
    (unit "builder OAuth secret stays a root-only runtime path and out of plaintext Nix stores" {
      path = "/run/secrets/builder-tailscale-oauth-secret";
      mode = "0400";
      owner = "root";
      sopsFileIsBuilderStore = true;
      violations = [ ];
      storeHasInjectedOauth = false;
    } (builderOauthObserved builder))
    (
      let
        observed = builderOauthObserved (
          withBuilderFixture (import ./fixtures/linux-builder/builder-oauth-store.nix)
        );
      in
      unit "builder OAuth secret wiring detects an injected plaintext credential"
        {
          injected = true;
          violations = [ "oauth" ];
        }
        {
          injected = observed.storeHasInjectedOauth;
          inherit (observed) violations;
        }
    )
    (sourceCase "documents the Linux builder store layout, sources, and recipients" section
      [
        "secrets/linux-builder.yaml"
        "builder-ssh-host-key"
        "builder-authorized-keys"
        "builder-tailscale-oauth-secret"
        "secrets/Brandons-MacBook-Pro.yaml"
        "linux-builder-client-key"
        "secrets/fabro-vm.yaml"
        "&host_linux_builder"
        "&host_personal"
        "op://Private/sops-age-key-linux-builder/notesPlain"
        "op://Infrastructure/Linux-Builder Host Key/private key?ssh-format=openssh"
        "op://Infrastructure/mac-builder authorized keys/notesPlain"
        "op://Infrastructure/mac-builder Tailscale OAuth/Client Secret"
        "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh"
        "op://Infrastructure/Brandons Mac Linux nix remote builder key/private key"
      ]
      [
        {
          label = "fails-closed-recipients";
          pattern = "fails closed";
          text = sectionLower;
        }
      ]
    )
    (sourceCase "documents the bootstrap order and the builder sync commands" section
      [
        "linux-builder-sync-from-1password"
        "Syncing the stores from 1Password"
        "nix run '.#fabro-sync-from-1password'"
        "linux-builder-deploy"
        "/var/lib/sops-nix/key.txt"
        "op signin"
      ]
      [
        {
          label = "age-key-before-first-deploy";
          pattern = "age key.{0,4000}linux-builder-deploy";
          text = sectionLower;
        }
        {
          label = "sync-exit-codes";
          pattern = "exit code";
          text = sectionLower;
        }
        {
          label = "never-mints-or-generates";
          pattern = "(never|does not) (mints?|generates?|rotates?)";
          text = sectionLower;
        }
      ]
    )
    (unit "the documented builder sync command resolves to the checked-in script"
      {
        program = "linux-builder-sync-from-1password";
        hasContinuation = true;
        expressionImportsScript = true;
        expressionResolvesFlake = true;
        expressionAllowsUnfree = true;
        readmeUsesNixRun = false;
        scriptProducesProgram = true;
      }
      {
        inherit (invocation) program hasContinuation;
        expressionImportsScript = lib.hasInfix "scripts/linux-builder-sync-from-1password.nix" invocation.expression;
        expressionResolvesFlake = lib.hasInfix "builtins.getFlake" invocation.expression;
        expressionAllowsUnfree = lib.hasInfix "allowUnfree = true" invocation.expression;
        readmeUsesNixRun = search "nix run ['\"]?\\.#linux-builder-sync-from-1password" readme;
        scriptProducesProgram = lib.hasInfix "name = \"linux-builder-sync-from-1password\";" builderSyncScript;
      }
    )
    (sourceCase "documents the builder Tailscale credential, tag ownership, and SSH-only grants" section
      [
        "tag:nix-remote-builder"
        "auth_keys"
        "builder-tailscale-auth"
        "/run/secrets/builder-tailscale-oauth-secret"
        "linux-builder.tuxedo-musical.ts.net"
      ]
      [
        {
          label = "shared-tag";
          pattern = "shared";
          text = sectionLower;
        }
        {
          label = "admin-console";
          pattern = "admin console";
          text = sectionLower;
        }
        {
          label = "external-policy";
          pattern = "(not|outside)([^.[:space:]]|[ ])*repository";
          text = sectionLower;
        }
      ]
    )
    (sourceCase "documents runtime consumption and secret-safe verification" section
      [
        "/run/secrets/builder-authorized-keys"
        "/run/secrets/builder-ssh-host-key"
        "/home/builder/.ssh/authorized_keys"
        "/run/secrets/linux-builder-client-key"
        "builder-authorized-keys.service"
        "sops -d --extract"
        "ssh-keygen -y"
        "systemctl is-active"
        "tailscale status --json"
      ]
      [ ]
    )
    (sourceCase "documents host-key pin capture and verification" section
      [
        "certificates/linux-builder/ssh_host_ed25519_key.pub"
        "/run/secrets/builder-ssh-host-key"
        "op://Infrastructure/Linux-Builder Host Key/public key"
        "ssh-keygen -lf"
      ]
      [
        {
          label = "private-host-key";
          pattern = "private host key";
          text = sectionLower;
        }
        {
          label = "never-commit-private";
          pattern = "(never|not)([^.[:space:]]|[ ])*commit([^.[:space:]]|[ ])*private";
          text = sectionLower;
        }
        {
          label = "pin-mismatch-hard-failure";
          pattern = "(hard failure|fails closed)";
          text = sectionLower;
        }
      ]
    )
    (sourceCase "documents the post-provisioning live acceptance sequence" section
      [
        "lima-vmctl shell fabro"
        "--no-link --print-out-paths"
        "aarch64-linux"
        "aarch64-darwin"
        "x86_64-linux"
        "lima-vmctl stop linux-builder"
        "max-jobs"
      ]
      [
        {
          label = "confirms-output-on-builder";
          pattern = "test -e";
          text = sectionLower;
        }
        {
          label = "no-local-fallback";
          pattern = "no local (build|fallback)";
          text = sectionLower;
        }
      ]
    )
    (unit "points operators at the design Operator Provisioning section"
      {
        designLinked = true;
        provisioningHeading = true;
        designHasHeading = true;
      }
      {
        designLinked = lib.hasInfix ".kiro/specs/create-a-linux-nix-remote-builder-instance/design.md" section;
        provisioningHeading = lib.hasInfix "## Operator Provisioning" section;
        designHasHeading = builtins.elem "## Operator Provisioning" (lib.splitString "\n" design);
      }
    )
    (unit "records no private key or credential values"
      {
        privateKey = false;
        ageSecret = false;
        oauthToken = false;
      }
      {
        privateKey = search "-----BEGIN [A-Z ]*PRIVATE KEY-----" readme;
        ageSecret = search "AGE-SECRET-KEY-1[0-9A-Za-z]{20,}" readme;
        oauthToken = search "tskey-[A-Za-z0-9]{10,}" readme;
      }
    )
  ];
}
