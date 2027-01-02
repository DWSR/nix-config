{
  inputs,
  self,
  ...
}:
let
  inherit (inputs) nixpkgs;
  compat = import ../../flake/compat.nix;
  systems = [
    "aarch64-darwin"
    "aarch64-linux"
  ];
  forAllSystems = nixpkgs.lib.genAttrs systems;
  pkgsFor =
    system:
    import nixpkgs {
      inherit system;
      config.allowUnfree = true;
      overlays = [
        self.overlays.unstable-packages
        self.overlays.custom-packages
      ];
    };
in
{
  config.repo.exports.host-base = {
    apps = forAllSystems (system: {
      git-cache-clone = {
        type = "app";
        program = "${inputs.area-home-base.packages.${system}.git-cache-clone}/bin/git-cache-clone";
      };
      git-clone-isolation = {
        type = "app";
        program = "${inputs.area-home-base.packages.${system}.git-cache-clone}/bin/git-cache-clone";
      };
    });

    checks = forAllSystems (
      system:
      let
        pkgs = pkgsFor system;
        rootPersonalTailscaleIntegration = import ../../checks/integration/root-personal-tailscale.nix {
          inherit pkgs;
          inherit (inputs) nixtest;
        };
      in
      {
        git-clone-isolation-host =
          let
            hmConfig = self.darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama;
            gci = hmConfig.programs.git-clone-isolation;
            packageNames = map (pkg: pkg.name or pkg.pname or "") hmConfig.home.packages;
            report = ''
              host=Brandons-MacBook-Pro
              enabled=${pkgs.lib.boolToString gci.enable}
              packageInHomePackages=${pkgs.lib.boolToString (builtins.elem "git-cache-clone" packageNames)}
              cacheRoot=${gci.cacheRoot}
              cloneRoot=${gci.cloneRoot}
              defaultBranch=${gci.defaultBranch}
            '';
          in
          assert pkgs.lib.assertMsg gci.enable
            "git-clone-isolation-host: the personal profile must enable programs.git-clone-isolation";
          assert pkgs.lib.assertMsg (builtins.elem "git-cache-clone" packageNames)
            "git-clone-isolation-host: the personal profile must install the git-cache-clone wrapper";
          assert pkgs.lib.assertMsg (
            gci.cacheRoot == "${hmConfig.xdg.stateHome}/git-clone-isolation"
          ) "git-clone-isolation-host: cacheRoot must derive from xdg.stateHome";
          assert pkgs.lib.assertMsg (
            gci.cloneRoot == "${hmConfig.home.homeDirectory}/scratch"
          ) "git-clone-isolation-host: cloneRoot must derive from home.homeDirectory";
          assert pkgs.lib.assertMsg (
            gci.defaultBranch == "main"
          ) "git-clone-isolation-host: default branch must stay main";
          pkgs.runCommand "git-clone-isolation-host" { inherit report; } ''
            printf '%s\n' "$report" > $out
          '';
        nixtest-root-personal-tailscale =
          let
            personalHost = self.darwinConfigurations."Brandons-MacBook-Pro";
          in
          rootPersonalTailscaleIntegration {
            root = {
              inherit (self) darwinConfigurations;
            };
            personal = personalHost.config.home-manager.users.brandonmcnama;
          };
      }
      // (compat.reExport {
        origin = "home-base";
        names = [
          "git-cache-clone"
          "git-cache-clone-package"
          "git-clone-isolation"
          "git-clone-isolation-package"
        ];
        source = inputs.area-home-base.checks.${system};
      })
    );
  };

  config.repo.features.host-base = {
    darwin."Brandons-MacBook-Pro" = {
      imports = [
        ../../configurations/common-darwin
      ];
    };
    darwin."mac-builder" = { };

    nixos = {
      Talos = { };
      hephaestus = { };
      installer = { };
      "installer-aarch64" = { };
      "linux-builder" = { };
      "fabro-vm" = { };
    };

    home."Brandons-MacBook-Pro" = {
      imports = [
        inputs.nix-index-database.homeModules.nix-index
        inputs.direnv-instant.homeModules.direnv-instant
        inputs.area-home-base.homeManagerModules.atuin
        inputs.area-home-base.homeManagerModules.gh-cli
        inputs.area-home-base.homeManagerModules.git
        inputs.area-home-base.homeManagerModules.git-hooks
        inputs.area-home-base.homeManagerModules.git-clone-isolation
        inputs.area-home-base.homeManagerModules.ssh
        inputs.area-home-base.homeManagerModules.starship
        inputs.area-home-base.homeManagerModules.tailscale-serve
        inputs.area-home-base.homeManagerModules.zellij
        inputs.area-home-base.homeManagerModules.zsh
        ../../home-manager/common/launchd-activation.nix
        ../../home-manager/common/stylix.nix
      ];
      programs.git-clone-isolation.enable = true;
    };
  };
}
