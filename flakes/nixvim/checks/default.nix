# Standalone Nixvim tiers against a minimal Home Manager fixture. The fixture
# carries the area's Nixvim, Stylix, shared-package, and NixNeovimPlugins
# context; it never evaluates a personal host or the root flake.
{
  system,
  nixpkgs,
  stylix,
  home-manager,
  nixneovimplugins,
  packages,
  homeManagerModules,
  overlays,
}:
let
  inherit (nixpkgs) lib;

  # nixpkgs-unstable no longer carries x86_64-darwin, where CI has no builder.
  # The fixture only needs the plugins to exist so the x86 check evaluates; the
  # real unstable package context is exercised on the supported systems.
  unstableOverlay =
    if system == "x86_64-darwin" then
      final: _prev: {
        unstable = final;
      }
    else
      packages.overlays.unstable-packages;

  pkgs = import nixpkgs {
    inherit system;
    config.allowUnfree = true;
    overlays = [
      unstableOverlay
      overlays.editor
      nixneovimplugins.overlays.default
    ];
  };

  testDir = ../tests;

  homeManager = home-manager.lib.homeManagerConfiguration {
    inherit pkgs;
    minimal = true;
    modules = [
      "${home-manager}/modules/programs/neovim"
      stylix.homeModules.stylix
      {
        home.username = "nixvim-fixture";
        home.homeDirectory = "/home/nixvim-fixture";
        home.stateVersion = "26.05";

        # Stylix's autoloaded targets define options for programs this minimal
        # fixture does not import. Root disables the same check for the same
        # reason in `home-manager/common/stylix.nix`.
        _module.check = lib.mkForce false;

        stylix.enable = true;
        stylix.autoEnable = false;
        stylix.polarity = "dark";
        stylix.base16Scheme = "${pkgs.base16-schemes}/share/themes/nord.yaml";
        stylix.targets.nixvim = {
          enable = true;
          plugin = "base16-nvim";
          transparentBackground.main = true;
        };
      }
      homeManagerModules.nixvim
      {
        nixvim-extra.shadowenv.enable = true;
      }
    ];
  };

  cfg = homeManager.config;
  nvimPackage = cfg.programs.nixvim.build.package;

  expectedKeys = [
    "af"
    "if"
    "ac"
    "ic"
    "aa"
    "ia"
    "]m"
    "]]"
    "[m"
    "[["
  ];
  missingKeys = builtins.filter (
    key: !(builtins.any (k: (k.key or null) == key) cfg.programs.nixvim.keymaps)
  ) expectedKeys;

  tier2 =
    pkgs.runCommand "nixvim-config-fixture-${system}"
      {
        nativeBuildInputs = [ nvimPackage ];
      }
      ''
        export HOME=$(mktemp -d)
        nvim --headless -c "luafile ${testDir}/run-tier2.lua" 2>&1
        touch $out
      '';

  tier3 =
    pkgs.runCommand "nixvim-integration-fixture-${system}"
      {
        nativeBuildInputs = [
          nvimPackage
          pkgs.git
          pkgs.nixd
          pkgs.lua-language-server
          pkgs.bash-language-server
          pkgs.nixfmt
          pkgs.shfmt
          pkgs.stylua
        ];
      }
      ''
        export HOME=$(mktemp -d)
        mkdir -p $HOME/test && cd $HOME/test
        git init -q
        git config user.email "test@test.com"
        git config user.name "test"
        cp -r ${testDir}/fixtures/* .
        git add . && git commit -q -m "init"
        nvim --headless -c "luafile ${testDir}/run-tier3.lua" 2>&1
        touch $out
      '';
in
{
  nixvim-smoke-fixture = cfg.programs.nixvim.build.test;

  nixvim-config-fixture = tier2;

  nixvim-integration-fixture = tier3;

  nixvim-textobjects-keymaps-fixture =
    assert lib.assertMsg (missingKeys == [ ])
      "nixvim fixture: treesitter-textobjects keymaps missing from programs.nixvim.keymaps: ${lib.concatStringsSep " " missingKeys}";
    pkgs.runCommand "nixvim-textobjects-keymaps-fixture-${system}" { } ''
      printf 'treesitter-textobjects keymaps declared on the nixvim fixture\n' > $out
    '';
}
