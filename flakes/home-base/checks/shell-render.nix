{
  system,
  nixpkgs,
  home-manager,
  packages,
  homeManagerModules,
  zellij,
  zellijPlugins,
}:
let
  inherit (nixpkgs) lib;

  # nixpkgs-unstable no longer carries x86_64-darwin. The fixture only renders
  # the module graph, so provide a neutral gh-stack stand-in there instead of
  # importing the unsupported unstable package set and reuse the stable
  # rustPlatform for the evaluation-only zellij pin. The supported systems use
  # the shared packages area overlay, matching the host package context.
  unstableOverlay =
    if system == "x86_64-darwin" then
      final: _prev: {
        unstable = {
          gh-stack = final.runCommand "home-base-fixture-gh-stack" { } "touch $out";
          inherit (final) rustPlatform;
        };
      }
    else
      packages.overlays.unstable-packages;

  # Apply the same pinned zellij context the host composes from the area,
  # rather than falling back to the bare nixpkgs package.
  pkgs = import nixpkgs {
    inherit system;
    config.allowUnfree = true;
    overlays = [
      unstableOverlay
      zellijPlugins
      zellij
    ];
  };

  # git.nix and zellij.nix read the Stylix palette. The area owns the modules,
  # not the personal host's theme, so the fixture supplies a neutral base16
  # palette instead of importing Stylix or a host configuration.
  stylixFixture = {
    lib.stylix.colors.withHashtag = {
      base00 = "#2e3440";
      base01 = "#3b4252";
      base02 = "#434c5e";
      base03 = "#4c566a";
      base04 = "#d8dee9";
      base05 = "#e5e9f0";
      base06 = "#eceff4";
      base07 = "#8fbcbb";
      base08 = "#bf616a";
      base09 = "#d08770";
      base0A = "#ebcb8b";
      base0B = "#a3be8c";
      base0C = "#88c0d0";
      base0D = "#81a1c1";
      base0E = "#b48ead";
      base0F = "#5e81ac";
    };
  };

  # The area owns the zsh cache for the external direnv-instant module, but the
  # standalone fixture has no direnv-instant input. Supply the option surface
  # the module reads with a neutral hook so the shell render stays host-free.
  direnvInstantFixture =
    { lib, pkgs, ... }:
    {
      options.programs.direnv-instant = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = false;
        };
        enableZshIntegration = lib.mkOption {
          type = lib.types.bool;
          default = false;
        };
        finalPackage = lib.mkOption {
          type = lib.types.package;
          default = pkgs.writeShellScriptBin "direnv-instant" ''
            echo 'export DIRENV_INSTANT_FIXTURE=1'
          '';
        };
      };
    };

  homeManager = home-manager.lib.homeManagerConfiguration {
    inherit pkgs;
    minimal = true;
    modules = [
      (_: {
        home.username = "home-base-fixture";
        home.homeDirectory = "/home/home-base-fixture";
        home.stateVersion = "26.05";
      })
      stylixFixture
      direnvInstantFixture

      "${home-manager}/modules/programs/atuin.nix"
      "${home-manager}/modules/programs/bat.nix"
      "${home-manager}/modules/programs/command-not-found"
      "${home-manager}/modules/programs/delta.nix"
      "${home-manager}/modules/programs/diff-highlight.nix"
      "${home-manager}/modules/programs/diff-so-fancy.nix"
      "${home-manager}/modules/programs/difftastic.nix"
      "${home-manager}/modules/programs/direnv.nix"
      "${home-manager}/modules/programs/emacs.nix"
      "${home-manager}/modules/programs/eza.nix"
      "${home-manager}/modules/programs/fd.nix"
      "${home-manager}/modules/programs/fish.nix"
      "${home-manager}/modules/programs/fzf.nix"
      "${home-manager}/modules/programs/gh-dash.nix"
      "${home-manager}/modules/programs/gh.nix"
      "${home-manager}/modules/programs/ghostty.nix"
      "${home-manager}/modules/programs/git.nix"
      "${home-manager}/modules/programs/gpg.nix"
      "${home-manager}/modules/programs/home-manager.nix"
      "${home-manager}/modules/programs/jq.nix"
      "${home-manager}/modules/programs/jqp.nix"
      "${home-manager}/modules/programs/jujutsu.nix"
      "${home-manager}/modules/programs/k9s.nix"
      "${home-manager}/modules/programs/man"
      "${home-manager}/modules/programs/neovim"
      "${home-manager}/modules/programs/nix-index.nix"
      "${home-manager}/modules/programs/nix-your-shell.nix"
      "${home-manager}/modules/programs/opencode.nix"
      "${home-manager}/modules/programs/pandoc.nix"
      "${home-manager}/modules/programs/patdiff.nix"
      "${home-manager}/modules/programs/pay-respects.nix"
      "${home-manager}/modules/programs/readline.nix"
      "${home-manager}/modules/programs/riff.nix"
      "${home-manager}/modules/programs/ripgrep.nix"
      "${home-manager}/modules/programs/ssh.nix"
      "${home-manager}/modules/programs/starship.nix"
      "${home-manager}/modules/programs/tealdeer.nix"
      "${home-manager}/modules/programs/vim.nix"
      "${home-manager}/modules/programs/zellij.nix"
      "${home-manager}/modules/programs/zoxide.nix"

      "${home-manager}/modules/services/tldr-update.nix"

      homeManagerModules.atuin
      homeManagerModules.gh-cli
      homeManagerModules.git
      homeManagerModules.git-hooks
      homeManagerModules.ssh
      homeManagerModules.starship
      homeManagerModules.tailscale-serve
      homeManagerModules.zellij
      homeManagerModules.zsh
    ];
  };

  cfg = homeManager.config;
  zshInit = cfg.programs.zsh.initContent;
in
assert lib.assertMsg cfg.programs.zsh.enable "home-base: zsh must render";
assert lib.assertMsg (
  cfg.programs.zsh.defaultKeymap == "viins"
) "home-base: zsh defaultKeymap must stay viins";
assert lib.assertMsg (
  cfg.programs.zsh.history.save == 1000000000
) "home-base: zsh history.save must stay at the baseline value";
assert lib.assertMsg cfg.programs.starship.enable "home-base: starship must render";
assert lib.assertMsg cfg.programs.atuin.enable "home-base: atuin must render";
assert lib.assertMsg (
  cfg.programs.atuin.settings.keymap_mode == "vim-insert"
) "home-base: atuin must keep the vim-insert keymap";
assert lib.assertMsg cfg.programs.git.enable "home-base: git must render";
assert lib.assertMsg (
  cfg.programs.git.settings.user.name == "Brandon McNama"
) "home-base: git user.name must stay at the shared shell baseline";
assert lib.assertMsg cfg.programs.git.signing.signByDefault
  "home-base: git signing must stay enabled";
assert lib.assertMsg cfg.programs.ssh.enable "home-base: ssh must render";
assert lib.assertMsg (
  cfg.programs.ssh.extraConfig != ""
) "home-base: ssh must keep its shared extraConfig";
assert lib.assertMsg cfg.programs.gh.enable "home-base: gh must render";
assert lib.assertMsg (
  builtins.length cfg.programs.gh.extensions > 0
) "home-base: gh must keep its extensions";
assert lib.assertMsg cfg.programs.zellij.enable "home-base: zellij must render";
assert lib.assertMsg (lib.hasInfix "zjstatus" cfg.home.zellij.statusBarPane)
  "home-base: zellij status bar must keep zjstatus";
assert lib.assertMsg (
  cfg.programs.zellij.package.version == "0.44.1"
) "home-base: zellij must use the area-owned 0.44.1 pin";
assert lib.assertMsg (
  cfg.home.tailscaleServe.enable == false
) "home-base: Tailscale Serve must stay dormant without a host declaration";
assert lib.assertMsg (
  cfg.home.tailscaleServe._renderedCommands == [ ]
) "home-base: dormant Tailscale Serve must render no commands";
assert lib.assertMsg (
  !(cfg.home.activation ? tailscaleServe)
) "home-base: dormant Tailscale Serve must add no activation entry";
assert lib.assertMsg (
  cfg.home.username == "home-base-fixture"
) "home-base: the fixture must not require a personal host identity";
assert lib.assertMsg (
  builtins.stringLength zshInit > 0
) "home-base: zsh must render its cached shell init";

pkgs.runCommand "home-base-shell-render-${system}"
  {
    zshDefaultKeymap = cfg.programs.zsh.defaultKeymap;
    zshHistorySave = toString cfg.programs.zsh.history.save;
    zshInitLength = toString (builtins.stringLength zshInit);
    starshipEnabled = lib.boolToString cfg.programs.starship.enable;
    atuinEnabled = lib.boolToString cfg.programs.atuin.enable;
    gitEnabled = lib.boolToString cfg.programs.git.enable;
    sshEnabled = lib.boolToString cfg.programs.ssh.enable;
    ghEnabled = lib.boolToString cfg.programs.gh.enable;
    zellijEnabled = lib.boolToString cfg.programs.zellij.enable;
    zellijVersion = cfg.programs.zellij.package.version;
    tailscaleServeEnabled = lib.boolToString cfg.home.tailscaleServe.enable;
  }
  ''
    test "$zshDefaultKeymap" = "viins"
    test "$zshHistorySave" = "1000000000"
    test "$zshInitLength" -gt 0
    test "$starshipEnabled" = "true"
    test "$atuinEnabled" = "true"
    test "$gitEnabled" = "true"
    test "$sshEnabled" = "true"
    test "$ghEnabled" = "true"
    test "$zellijEnabled" = "true"
    test "$zellijVersion" = "0.44.1"
    test "$tailscaleServeEnabled" = "false"
    touch $out
  ''
