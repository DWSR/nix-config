# Root-owned Fabro Darwin Nixtest cases (spec nixtest-root-contracts, task 2.2;
# Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The subjects are the actual `nixosConfigurations.fabro-vm.config` and
# `darwinConfigurations.mac-builder.config`. The disabled-dispatch case extends
# the real guest with a fixed fixture module. The live validator and sandbox
# sources are read as static source contracts. No renderer, smoke command,
# validator, auth wrapper, build, or service command runs here; those stay with
# the retained runtime suites.
{
  lib,
  guest,
  withGuestFixture,
  builder,
  tailscaleDefaultPackage,
  macBuilderDeploy,
  macBuilderReadiness,
  src,
  ...
}:
let
  inherit (lib)
    drop
    hasInfix
    hasPrefix
    hasSuffix
    take
    toLower
    ;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  indexOf =
    value: list:
    let
      indices = lib.range 0 (builtins.length list - 1);
      matches = builtins.filter (index: builtins.elemAt list index == value) indices;
    in
    if matches == [ ] then null else builtins.head matches;

  dispatch = guest.systemd.services.fabro-darwin-builders;
  daemon = guest.systemd.services.nix-daemon;
  dispatchOptions = guest.fabro.darwinBuilder;
  image = guest.fabro.sandboxImage;

  disabledGuest = withGuestFixture (import ./fixtures/fabro-darwin/darwin-builder-disabled.nix);

  guestSecrets = {
    client = {
      inherit (guest.sops.secrets."build-client-key")
        path
        mode
        owner
        group
        restartUnits
        ;
    };
    host = {
      inherit (guest.sops.secrets."build-host-key")
        path
        mode
        owner
        group
        restartUnits
        ;
    };
    linuxClient = {
      inherit (guest.sops.secrets."linux-builder-client-key")
        path
        mode
        owner
        group
        restartUnits
        ;
    };
  };

  expectedOnePassword = {
    build-client-key = "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh";
    build-host-key = "op://Infrastructure/Fabro mac-builder Build Credentials/Host Public Key";
    linux-builder-client-key = "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh";
  };

  onePassword = {
    build-client-key = guest.fabro.onePasswordSecrets."build-client-key" or null;
    build-host-key = guest.fabro.onePasswordSecrets."build-host-key" or null;
    linux-builder-client-key = guest.fabro.onePasswordSecrets."linux-builder-client-key" or null;
  };

  mappingsValid =
    mappings:
    builtins.all (name: (mappings.${name} or null) == expectedOnePassword.${name}) (
      builtins.attrNames expectedOnePassword
    );

  forbiddenSandboxTokens = [
    "build-client-key"
    "build-host-key"
    "/run/secrets/"
    "tailscale"
    "tailnet"
    "tag:fabro"
    "tag:nix-remote-builder"
  ];

  sandboxViolations =
    text: builtins.filter (token: search (lib.escapeRegex token) (toLower text)) forbiddenSandboxTokens;

  wiringText = builtins.toJSON {
    mounts = guest.virtualisation.containers.containersConf.settings.containers.mounts;
    inherit (image) imageConfig;
    sandbox = {
      image = guest.virtualisation.containers.containersConf.settings.containers;
      extraOptions = guest.virtualisation.podman.extraPackages or [ ];
    };
    sandboxImage = {
      inherit (image)
        name
        tag
        imageConfig
        ;
      contents = map (package: package.name or package.pname or "") image.contents;
      copyToRoot = image.copyToRoot.name;
      archive = image.archive.name;
    };
    imageContents = map (package: package.name or package.pname or "") image.contents;
    copyToRoot = image.copyToRoot.name;
  };

  sandboxSource = builtins.readFile (src + "/flakes/fabro-vm/sandbox.nix");
  imageSource = builtins.readFile (src + "/flakes/fabro-vm/sandbox-image.nix");

  validatorSource = builtins.readFile (src + "/scripts/fabro-darwin-live-validate.nix");

  unitText = dispatch.serviceConfig.ExecStart;

  poison = {
    client = "PRIVATE-CLIENT-KEY-FILE-CONTENTS-POISON-DO-NOT-LEAK";
    host = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f linux-builder\n";
    authorized = "AUTHORIZED-PUBLIC-KEY-FILE-CONTENTS-POISON-DO-NOT-LEAK";
  };

  guestProjection = {
    machinesFile = guest.fabro.darwinBuilder.machinesFile;
    inherit (guest.nix.settings) builders;
    etcMachines = guest.environment.etc."nix/machines" or null;
    inherit unitText;
  };

  builderActivation = builder.system.activationScripts.postActivation.text;
  activationBeforeSecretMaterial = builtins.head (
    lib.splitString "secret_file=\"/run/secrets/builder-authorized-keys\"" builderActivation
  );
  builderDeniedPatterns = "(build|queue|scheduler|api)";
  tailscaled = builder.launchd.daemons.tailscaled;
  tailscaleArgs = tailscaled.serviceConfig.ProgramArguments;
  authDaemon = builder.launchd.daemons.mac-builder-tailscale-auth;
  authArgs = authDaemon.serviceConfig.ProgramArguments;
  authTailscaleIndex = indexOf "--tailscale" authArgs;
  authTailscaleArg = builtins.elemAt authArgs (authTailscaleIndex + 1);
  authWrapperArgs = drop 4 authArgs;
  generatedTailscaledPlist = builder.environment.launchDaemons."com.tailscale.tailscaled.plist";
  tailscaleSecret = builder.sops.secrets."builder-tailscale-oauth-secret";
  authorizedKeysSecret = builder.sops.secrets."builder-authorized-keys";
  nixBuilder = builder.users.users.nix-builder;
  sopsDaemon = builder.launchd.daemons.sops-install-secrets;
  activationLower = toLower builderActivation;
in
{
  suites."root/fabro-darwin".tests = [
    {
      name = "guest dispatch options expose the dedicated Linux builder inputs";
      type = "assertions";
      assertions = {
        "the Linux machine targets the tagged Linux builder" =
          dispatchOptions.linuxMachine.hostName == "linux-builder.tuxedo-musical.ts.net"
          && dispatchOptions.linuxMachine.system == "aarch64-linux"
          && dispatchOptions.linuxMachine.maxJobs == 4;
        "the Linux client key uses the runtime secret path" =
          dispatchOptions.linuxClientKeyPath == "/run/secrets/linux-builder-client-key";
        "the pinned Linux host key is a store path with context" =
          search "^/nix/store/[a-z0-9]+-linux-builder-ssh_host_ed25519_key\\.pub$" dispatchOptions.linuxHostKeyPath
          && builtins.hasContext dispatchOptions.linuxHostKeyPath;
        "the machines file uses the runtime directory" =
          dispatchOptions.machinesFile == "/run/fabro-darwin-builders/machines";
        "the renderer passes the Linux builder flags" =
          hasInfix "--linux-host-name linux-builder.tuxedo-musical.ts.net" unitText
          && hasInfix "--linux-system aarch64-linux" unitText
          && hasInfix "--linux-max-jobs 4" unitText
          && hasInfix "--linux-client-key /run/secrets/linux-builder-client-key" unitText
          && search "--linux-host-key /nix/store/[a-z0-9]+-linux-builder-ssh_host_ed25519_key\\.pub" unitText;
      };
    }
    {
      name = "guest dispatch option defaults remain available when dispatch is disabled";
      type = "assertions";
      assertions = {
        "dispatch is disabled" = !disabledGuest.fabro.darwinBuilder.enable;
        "the Linux machine defaults remain available" =
          disabledGuest.fabro.darwinBuilder.linuxMachine.hostName == "linux-builder.tuxedo-musical.ts.net"
          && disabledGuest.fabro.darwinBuilder.linuxMachine.system == "aarch64-linux"
          && disabledGuest.fabro.darwinBuilder.linuxMachine.maxJobs == 4;
        "the Linux client key default remains the runtime path" =
          disabledGuest.fabro.darwinBuilder.linuxClientKeyPath == "/run/secrets/linux-builder-client-key";
        "the pinned Linux host key remains a store path with context" =
          search "^/nix/store/[a-z0-9]+-linux-builder-ssh_host_ed25519_key\\.pub$" disabledGuest.fabro.darwinBuilder.linuxHostKeyPath
          && builtins.hasContext disabledGuest.fabro.darwinBuilder.linuxHostKeyPath;
        "the Darwin machine defaults remain available" =
          disabledGuest.fabro.darwinBuilder.machine.hostName == "mac-builder.tuxedo-musical.ts.net"
          && disabledGuest.fabro.darwinBuilder.machine.sshUser == "nix-builder"
          && disabledGuest.fabro.darwinBuilder.machine.system == "aarch64-darwin"
          && disabledGuest.fabro.darwinBuilder.machine.maxJobs == 4
          && disabledGuest.fabro.darwinBuilder.machine.speedFactor == 2;
        "the Darwin secret defaults remain the runtime paths" =
          disabledGuest.fabro.darwinBuilder.clientKeyPath == "/run/secrets/build-client-key"
          && disabledGuest.fabro.darwinBuilder.hostKeyPath == "/run/secrets/build-host-key"
          && disabledGuest.fabro.darwinBuilder.machinesFile == "/run/fabro-darwin-builders/machines";
        "the renderer service is not declared" =
          !(builtins.hasAttr "fabro-darwin-builders" disabledGuest.systemd.services);
      };
    }
    {
      name = "fabro-vm enables dispatch and Nix distributed builds from the real configuration";
      type = "assertions";
      assertions = {
        "dispatch is enabled" = dispatchOptions.enable;
        "the Darwin machine targets the tagged Mac builder" =
          dispatchOptions.machine.hostName == "mac-builder.tuxedo-musical.ts.net"
          && dispatchOptions.machine.sshUser == "nix-builder"
          && dispatchOptions.machine.system == "aarch64-darwin"
          && dispatchOptions.machine.maxJobs == 4
          && dispatchOptions.machine.speedFactor == 2;
        "the build secrets use their runtime paths" =
          dispatchOptions.clientKeyPath == "/run/secrets/build-client-key"
          && dispatchOptions.hostKeyPath == "/run/secrets/build-host-key"
          && dispatchOptions.linuxClientKeyPath == "/run/secrets/linux-builder-client-key";
        "the Linux host key is a pinned store path with context" =
          search "^/nix/store/[a-z0-9]+-linux-builder-ssh_host_ed25519_key\\.pub$" dispatchOptions.linuxHostKeyPath
          && builtins.hasContext dispatchOptions.linuxHostKeyPath;
        "distributed builds use the runtime machines file" =
          guest.nix.distributedBuilds
          && guest.nix.settings.max-jobs == 0
          && guest.nix.buildMachines == [ ]
          && guest.nix.settings.builders == "@${dispatchOptions.machinesFile}"
          && hasPrefix "@" guest.nix.settings.builders
          && !(hasInfix "/nix/store/" guest.nix.settings.builders)
          && guest.nix.settings.builders-use-substitutes;
        "the renderer passes the Darwin builder flags" =
          hasInfix "--host-name mac-builder.tuxedo-musical.ts.net" unitText
          && hasInfix "--system aarch64-darwin" unitText
          && hasInfix "--speed-factor 2" unitText;
        "the Nix daemon orders after the renderer" =
          builtins.elem "fabro-darwin-builders.service" daemon.after;
      };
    }
    {
      name = "renderer unit ordering, daemon ordering, and tmpfiles provision the machines file";
      type = "assertions";
      assertions = {
        "the renderer is a oneshot with a preserved runtime directory" =
          dispatch.serviceConfig.Type == "oneshot"
          && dispatch.serviceConfig.RuntimeDirectory == "fabro-darwin-builders"
          && (dispatch.serviceConfig.RuntimeDirectoryPreserve or null) == "yes";
        "the renderer follows secrets and precedes the Nix daemon" =
          builtins.elem "sops-install-secrets.service" dispatch.after
          && builtins.elem "sops-install-secrets.service" dispatch.wants
          && builtins.elem "nix-daemon.service" dispatch.before;
        "the Nix daemon wants and orders after, but does not require, the renderer" =
          builtins.elem "fabro-darwin-builders.service" daemon.wants
          && builtins.elem "fabro-darwin-builders.service" daemon.after
          && !(builtins.elem "fabro-darwin-builders.service" daemon.requires);
        "tmpfiles creates the private runtime machines file" =
          builtins.elem "f /run/fabro-darwin-builders/machines 0600 root root - -" guest.systemd.tmpfiles.rules;
      };
    }
    {
      name = "live validator restarts the guest daemon and allows its temporary local Nix expression import";
      type = "assertions";
      assertions = {
        "the validator restarts the guest Nix daemon" =
          hasInfix "lima_sudo \"$guest\" systemctl restart nix-daemon.service" validatorSource;
        "the validator reports a missing machines file" =
          hasInfix "Guest machines file is missing" validatorSource;
        "the validator builds its temporary importable expression" =
          hasInfix "nix build --no-link --impure --expr" validatorSource;
      };
    }
    {
      name = "both build secrets are declared at root-only runtime paths with unit restarts";
      type = "unit";
      expected = {
        client = {
          path = "/run/secrets/build-client-key";
          mode = "0400";
          owner = "root";
          group = "root";
          restartUnits = [
            "fabro-darwin-builders.service"
            "nix-daemon.service"
          ];
        };
        host = {
          path = "/run/secrets/build-host-key";
          mode = "0400";
          owner = "root";
          group = "root";
          restartUnits = [
            "fabro-darwin-builders.service"
            "nix-daemon.service"
          ];
        };
        linuxClient = {
          path = "/run/secrets/linux-builder-client-key";
          mode = "0400";
          owner = "root";
          group = "root";
          restartUnits = [
            "fabro-darwin-builders.service"
            "nix-daemon.service"
          ];
        };
        onePassword = expectedOnePassword;
      };
      actual = guestSecrets // {
        inherit onePassword;
      };
    }
    {
      name = "sandbox wiring retains exactly the shared store, daemon socket, and tmpfs mounts";
      type = "unit";
      expected = [
        "type=bind,source=/nix/store,destination=/nix/store,ro"
        "type=bind,source=/nix/var/nix/daemon-socket,destination=/nix/var/nix/daemon-socket"
        "type=tmpfs,destination=/tmp"
      ];
      actual = guest.virtualisation.containers.containersConf.settings.containers.mounts;
    }
    {
      name = "sandbox image uses the host Nix daemon and contains no builder trust or tailnet wiring";
      type = "assertions";
      assertions = {
        "the sandbox image uses the guest Nix daemon" =
          builtins.elem "NIX_REMOTE=daemon" image.imageConfig.Env;
        "the evaluated sandbox wiring has no build keys or tailnet membership" =
          sandboxViolations wiringText == [ ];
        "the sandbox source has no build keys or tailnet membership" =
          sandboxViolations sandboxSource == [ ];
        "the sandbox image source has no build keys or tailnet membership" =
          sandboxViolations imageSource == [ ];
      };
    }
    {
      name = "boundary assertions reject a missing 1Password mapping and leaked sandbox materials";
      type = "assertions";
      assertions = {
        "the real 1Password mappings are accepted" = mappingsValid onePassword;
        "a missing build client mapping is rejected" =
          !(mappingsValid (builtins.removeAttrs expectedOnePassword [ "build-client-key" ]));
        "a missing Linux client mapping is rejected" =
          !(mappingsValid (builtins.removeAttrs expectedOnePassword [ "linux-builder-client-key" ]));
        "a build-key reference is rejected" =
          sandboxViolations ''{"imageConfig":{"Env":["BUILDER_KEY=/run/secrets/build-client-key"]}}'' != [ ];
        "a tailnet auth key reference is rejected" =
          sandboxViolations ''{"imageConfig":{"Env":["TAILSCALE_AUTH_KEY=... "]}}'' != [ ];
      };
    }
    {
      name = "mac-builder tailnet module declares the open-source service and root-only OAuth secret";
      type = "assertions";
      assertions = {
        "the builder is an aarch64-darwin host without extra platforms" =
          builder.nixpkgs.hostPlatform.system == "aarch64-darwin"
          && (builder.nix.settings."extra-platforms" or null) == null;
        "the builder trusts root and nix-builder only through the baseline set" =
          builtins.elem "nix-builder" builder.nix.settings.trusted-users
          && builtins.elem "root" builder.nix.settings.trusted-users
          && !(nixBuilder.isAdmin or false)
          && nixBuilder.gid == 20
          && nixBuilder.uid == 502;
        "root has no authorized SSH keys" =
          (builder.users.users.root.openssh.authorizedKeys.keys or [ ]) == [ ];
        "OpenSSH is enabled with root login denied" =
          builder.services.openssh.enable && search "PermitRootLogin no" builder.services.openssh.extraConfig;
        "garbage collection and optimisation are automatic" =
          builder.nix.gc.automatic && builder.nix.optimise.automatic;
        "the authorized-keys secret is a runtime path" =
          authorizedKeysSecret.path == "/run/secrets/builder-authorized-keys";
        "activation installs the authorized keys for nix-builder" =
          hasInfix "secret_file=\"/run/secrets/builder-authorized-keys\"" builderActivation
          && hasInfix "install -m 0600 -o nix-builder -g staff" builderActivation;
        "SOPS activation precedes the authorized-keys materialization" =
          hasInfix "/run/secrets/builder-authorized-keys" builderActivation
          && hasInfix "sops-install-secrets" activationBeforeSecretMaterial;
        "the SOPS daemon runs at load without keep-alive" =
          sopsDaemon.serviceConfig.RunAtLoad && !sopsDaemon.serviceConfig.KeepAlive;
        "the stock nix-daemon LaunchDaemon is present" = builtins.any (name: hasInfix "nix-daemon" name) (
          builtins.attrNames builder.launchd.daemons
        );
        "deploy and readiness programs resolve to their binaries" =
          builtins.isString macBuilderDeploy
          && builtins.isString macBuilderReadiness
          && hasSuffix "/bin/mac-builder-deploy" macBuilderDeploy
          && hasSuffix "/bin/mac-builder-readiness" macBuilderReadiness;
        "Tailscale uses the open-source package and the auth daemon wrapper" =
          builder.services.tailscale.enable
          && toString builder.services.tailscale.package == toString tailscaleDefaultPackage
          && hasSuffix "/bin/tailscale" authTailscaleArg;
        "Home Manager is not enabled on the builder host" = (builder.home-manager.enable or false) == false;
        "the OAuth secret is a root-only runtime path in the wheel group" =
          tailscaleSecret.path == "/run/secrets/builder-tailscale-oauth-secret"
          && tailscaleSecret.mode == "0400"
          && tailscaleSecret.owner == "root"
          && tailscaleSecret.group == "wheel"
          && tailscaleSecret.key == "builder-tailscale-oauth-secret"
          && tailscaleSecret.name == "builder-tailscale-oauth-secret";
      };
    }
    {
      name = "mac-builder auth daemon waits for /nix and invokes the wrapper with the exact credential and node identity";
      type = "assertions";
      assertions = {
        "the daemon waits for the Nix store before exec" =
          take 4 authArgs == [
            "/bin/sh"
            "-c"
            "/bin/wait4path /nix/store && exec \"$@\""
            "mac-builder-tailscale-auth"
          ];
        "the wrapper is the mac-builder auth program" = search "mac-builder-tailscale-auth$" (
          builtins.head authWrapperArgs
        );
        "the wrapper receives the exact credential and node identity" =
          drop 1 authWrapperArgs == [
            "--auth-key-file"
            "/run/secrets/builder-tailscale-oauth-secret"
            "--hostname"
            "mac-builder"
            "--tag"
            "tag:nix-remote-builder"
            "--tailscale"
            authTailscaleArg
          ];
        "the daemon never receives the credential as an inline argument" =
          !(builtins.any (argument: lib.hasPrefix "--auth-key=" argument) authArgs);
        "the daemon runs at load and restarts with the baseline throttle" =
          authDaemon.serviceConfig.RunAtLoad
          && authDaemon.serviceConfig.KeepAlive
          && authDaemon.serviceConfig.ThrottleInterval == 30
          && authDaemon.serviceConfig.ProcessType == "Background"
          && lib.hasPrefix "/var/log/" authDaemon.serviceConfig.StandardOutPath
          && lib.hasPrefix "/var/log/" authDaemon.serviceConfig.StandardErrorPath;
        "the tailscaled plist carries the stock label and program arguments" =
          search "<key>Label</key>[[:space:]]*<string>com\\.tailscale\\.tailscaled</string>" generatedTailscaledPlist.text
          && hasInfix "<key>ProgramArguments</key>" generatedTailscaledPlist.text
          && generatedTailscaledPlist.target == "com.tailscale.tailscaled.plist";
        "tailscaled runs without SSH or an inline auth key" =
          hasSuffix "/bin/tailscaled" tailscaled.command
          && !(builtins.elem "--ssh" tailscaleArgs)
          && !(builtins.any (argument: hasInfix "auth-key" argument) tailscaleArgs);
      };
    }
    {
      name = "mac-builder endpoint has no bespoke build service, root SSH, or extra platforms";
      type = "assertions";
      assertions = {
        "the builder has no extra platforms" = (builder.nix.settings."extra-platforms" or null) == null;
        "root and nix-builder are the only trusted users" =
          builtins.elem "root" builder.nix.settings.trusted-users
          && builtins.elem "nix-builder" builder.nix.settings.trusted-users
          && builtins.filter (user: user != "root") builder.nix.settings.trusted-users == [ "nix-builder" ];
        "the builder trusts exactly the public caches" =
          builder.nix.settings.substituters == [
            "https://cache.nixos.org/"
            "https://nix-community.cachix.org"
          ]
          &&
            builder.nix.settings.trusted-public-keys == [
              "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY="
              "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
            ]
          && (builder.nix.settings."extra-substituters" or [ ]) == [ ]
          && (builder.nix.settings."post-build-hook" or null) == null;
        "no private cache host is trusted" =
          !(builtins.any (value: search "(attic|private|\\.internal)" (toLower value)) (
            builder.nix.settings.substituters ++ builder.nix.settings.trusted-public-keys
          ));
        "nix-builder is not an administrator and root login is denied" =
          !(nixBuilder.isAdmin or false) && search "PermitRootLogin no" builder.services.openssh.extraConfig;
        "no bespoke build service is declared" =
          builtins.filter (
            name: name != "mac-builder-tailscale-auth" && search "(^|[-.])${builderDeniedPatterns}($|[-.])" name
          ) (builtins.attrNames builder.launchd.daemons) == [ ];
      };
    }
    {
      name = "machines file is runtime-only and referenced through Nix builders @ path";
      type = "assertions";
      assertions = {
        "the machines file is the runtime path" =
          guestProjection.machinesFile == "/run/fabro-darwin-builders/machines";
        "the machines file is neither a store nor an etc path" =
          !(lib.hasPrefix "/nix/store/" guestProjection.machinesFile)
          && !(lib.hasPrefix "/etc/" guestProjection.machinesFile);
        "Nix builders reference the runtime machines file" =
          guestProjection.builders == "@${guestProjection.machinesFile}";
        "no evaluation-time machines file is declared" = guestProjection.etcMachines == null;
        "the renderer uses the runtime client key" =
          hasInfix "--client-key /run/secrets/build-client-key" guestProjection.unitText;
        "the renderer command contains no private key material" =
          !(search "PRIVATE CLIENT KEY" guestProjection.unitText);
      };
    }
    {
      name = "synthetic poisoned secret values never enter evaluated guest configuration or builder activation";
      type = "assertions";
      assertions = {
        "the evaluated guest projection contains no poisoned client key" =
          !(hasInfix poison.client (builtins.toJSON guestProjection));
        "the evaluated guest projection contains no poisoned host key" =
          !(hasInfix poison.host (builtins.toJSON guestProjection));
        "the evaluated guest projection contains no poisoned authorized key" =
          !(hasInfix poison.authorized (builtins.toJSON guestProjection));
        "the builder activation contains no poisoned client key" =
          !(hasInfix poison.client builderActivation);
        "the builder activation contains no poisoned host key" = !(hasInfix poison.host builderActivation);
        "the builder activation contains no poisoned authorized key" =
          !(hasInfix poison.authorized builderActivation);
        "the builder activation still resolves the authorized-keys runtime path" =
          hasInfix "/run/secrets/builder-authorized-keys" builderActivation;
      };
    }
    {
      name = "tailnet node identity is not configured as build-session authentication";
      type = "assertions";
      assertions = {
        "the tailscaled daemon does not enable SSH" = !(builtins.elem "--ssh" tailscaleArgs);
        "the tailscaled daemon receives no auth or authorized key arguments" =
          !(builtins.any (argument: search "(auth.key|authorized.key)" (toLower argument)) tailscaleArgs);
        "the auth daemon uses the dedicated OAuth file flag" = builtins.elem "--auth-key-file" authArgs;
        "the builder activation installs authorized_keys" = hasInfix "authorized_keys" builderActivation;
        "the builder activation has no tailnet identity wiring" =
          !(search "(tailscale|tailnet)" activationLower);
      };
    }
  ];
}
