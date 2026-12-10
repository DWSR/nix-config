# Root-owned Mac builder Nixtest cases (spec nixtest-root-contracts, task 2.2;
# Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The subject is the actual `darwinConfigurations.mac-builder.config` plus the
# actual personal Home Manager projection for the generated deploy and guest
# artifacts. Negative cache-policy cases extend the real host with fixed
# fixture modules. No deploy program, renderer, or host activation runs here;
# those stay with the legacy runtime suites.
{
  lib,
  builder,
  withBuilderFixture,
  personal,
  src,
  ...
}:
let
  inherit (lib)
    hasInfix
    hasSuffix
    toLower
    ;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  nixBuilderUser = "nix-builder";
  nixBuilderHome = "/Users/${nixBuilderUser}";

  poisonedValue = "POISONED_BUILDER_SECRET_VALUE";

  macGuest = personal.virtualisation.limaMacGuest;
  artifacts = {
    activationText = builder.system.activationScripts.postActivation.text;
    deployText = builtins.readFile (macGuest._deploy + "/bin/mac-builder-deploy");
    guestYaml = builtins.readFile macGuest._configYaml;
  };

  source = builtins.readFile (src + "/configurations/mac-builder/default.nix");
  sourceLower = toLower source;

  user = builder.users.users.nix-builder;

  hasVirtualisation = builder ? virtualisation;
  hasLimaVM = hasVirtualisation && builder.virtualisation ? limaVM;

  failedAssertions =
    cfg: map (entry: entry.message) (builtins.filter (entry: !entry.assertion) cfg.assertions);

  cachePolicy =
    cfg:
    let
      substituters = cfg.nix.settings.substituters;
      trustedPublicKeys = cfg.nix.settings.trusted-public-keys;
    in
    {
      inherit (cfg.nixpkgs.hostPlatform) system;
      extraPlatforms = cfg.nix.settings."extra-platforms" or null;
      inherit substituters trustedPublicKeys;
      extraSubstituters = cfg.nix.settings."extra-substituters" or [ ];
      postBuildHook = cfg.nix.settings."post-build-hook" or null;
      hasPrivateCache = builtins.any (value: search "(attic|private|\\.internal)" (toLower value)) (
        substituters ++ trustedPublicKeys
      );
      failedAssertions = failedAssertions cfg;
    };

  actualPolicy = cachePolicy builder;
  privateCachePolicy = cachePolicy (
    withBuilderFixture (import ./fixtures/mac-builder/private-cache-substituter.nix)
  );
  extraPlatformPolicy = cachePolicy (
    withBuilderFixture (import ./fixtures/mac-builder/extra-platforms.nix)
  );
in
{
  suites."root/mac-builder".tests = [
    {
      name = "evaluated mac-builder host is an aarch64-darwin builder host";
      type = "assertions";
      assertions = {
        "host platform is aarch64-darwin" = builder.nixpkgs.hostPlatform.system == "aarch64-darwin";
        "openssh is enabled with password authentication disabled" =
          builder.services.openssh.enable
          && search "PasswordAuthentication no" builder.services.openssh.extraConfig;
        "nix-builder is a trusted user" = builtins.elem nixBuilderUser builder.nix.settings.trusted-users;
        "nix-builder account matches the baseline" =
          user.name == nixBuilderUser
          && user.uid == 502
          && user.gid == 20
          && (user.isHidden or false)
          && user.createHome
          && user.home == nixBuilderHome
          && user.shell == "/bin/zsh"
          && (user.extraGroups or [ ]) == [ ];
        "nix-builder is not an admin or wheel user" =
          !(builtins.elem "admin" (user.extraGroups or [ ]))
          && !(builtins.elem "wheel" (user.extraGroups or [ ]));
        "garbage collection schedule and retention match the baseline" =
          builder.nix.gc.automatic
          && builder.nix.gc.interval.Weekday == 0
          && builder.nix.gc.interval.Hour == 3
          && builder.nix.gc.interval.Minute == 15
          && builder.nix.gc.options == "--delete-older-than 7d";
        "authorized-keys secret is declared root-wheel mode 0644" =
          builtins.elem "builder-authorized-keys" (builtins.attrNames builder.sops.secrets)
          && builder.sops.secrets."builder-authorized-keys".mode == "0644"
          && builder.sops.secrets."builder-authorized-keys".owner == "root"
          && builder.sops.secrets."builder-authorized-keys".group == "wheel";
        "default SOPS file is the mac-builder store" = hasSuffix "mac-builder.yaml" (
          toString builder.sops.defaultSopsFile
        );
        "the builder host has no Lima or virtualisation configuration" = !hasLimaVM && !hasVirtualisation;
      };
    }
    {
      name = "mac-builder configuration source has no Lima/image/provisioning/boot/FRE reference";
      type = "assertions";
      assertions = {
        "no lima reference" = !(search "lima" sourceLower);
        "no first-run reference" = !(search "first[[:space:]-]*run" sourceLower);
        "no FRE reference" = !(search "(^|[^[:alnum:]_])fre([^[:alnum:]_]|$)" sourceLower);
        "no provisioning reference" = !(search "provision" sourceLower);
        "no boot reference" = !(search "boot" sourceLower);
      };
    }
    {
      name = "rendered builder artifacts expose secret paths but never the poisoned value";
      type = "assertions";
      assertions = {
        "activation resolves the authorized-keys runtime secret" =
          hasInfix "secret_file=\"/run/secrets/builder-authorized-keys\"" artifacts.activationText;
        "activation uses the nix-builder SSH directory" =
          hasInfix "ssh_dir=\"${nixBuilderHome}/.ssh\"" artifacts.activationText;
        "activation targets the nix-builder authorized_keys file" =
          hasInfix "authorized_keys=\"$ssh_dir/authorized_keys\"" artifacts.activationText;
        "deploy script names the SOPS age key" = hasInfix "/var/lib/sops-nix/key.txt" artifacts.deployText;
        "activation contains no poisoned secret value" = !(hasInfix poisonedValue artifacts.activationText);
        "deploy script contains no poisoned secret value" = !(hasInfix poisonedValue artifacts.deployText);
        "guest YAML contains no poisoned secret value" = !(hasInfix poisonedValue artifacts.guestYaml);
      };
    }
    {
      name = "no rendered builder artifact contains the poisoned secret value";
      type = "assertions";
      assertions = {
        "activation contains the authorized-keys reference" =
          hasInfix "builder-authorized-keys" artifacts.activationText;
        "deploy script contains the SOPS key reference" = hasInfix "key.txt" artifacts.deployText;
        "activation contains no poisoned secret value" = !(hasInfix poisonedValue artifacts.activationText);
        "deploy script contains no poisoned secret value" = !(hasInfix poisonedValue artifacts.deployText);
        "guest YAML contains no poisoned secret value" = !(hasInfix poisonedValue artifacts.guestYaml);
      };
    }
    {
      name = "mac-builder evaluates to exactly the public cache keys and Darwin-only policy";
      type = "unit";
      expected = {
        system = "aarch64-darwin";
        extraPlatforms = null;
        substituters = [
          "https://cache.nixos.org/"
          "https://nix-community.cachix.org"
        ];
        trustedPublicKeys = [
          "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY="
          "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
        ];
        extraSubstituters = [ ];
        postBuildHook = null;
        hasPrivateCache = false;
        failedAssertions = [ ];
      };
      actual = actualPolicy;
    }
    {
      name = "mac-builder assertion rejects a private cache host in substituters";
      type = "unit";
      expected = {
        substituters = [
          "https://cache.nixos.org/"
          "https://nix-community.cachix.org"
          "https://attic.private.example"
        ];
        failedAssertions = [ "mac-builder cache policy must not include a private cache host" ];
      };
      actual = {
        inherit (privateCachePolicy) substituters failedAssertions;
      };
    }
    {
      name = "mac-builder assertion rejects extra-platforms";
      type = "unit";
      expected = {
        extraPlatforms = [ "x86_64-darwin" ];
        failedAssertions = [ "mac-builder must not configure nix.settings.extra-platforms" ];
      };
      actual = {
        inherit (extraPlatformPolicy) extraPlatforms failedAssertions;
      };
    }
  ];
}
