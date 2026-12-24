{
  pkgs,
  config,
  ...
}:
let
  hooksDir = "${config.xdg.configHome}/git/hooks";
  dispatcher = pkgs.callPackage ../scripts/git-hook-dispatcher/package.nix { };

  # All standard git hook stages
  allStages = [
    "applypatch-msg"
    "commit-msg"
    "post-applypatch"
    "post-checkout"
    "post-commit"
    "post-merge"
    "post-rewrite"
    "pre-applypatch"
    "pre-commit"
    "pre-merge-commit"
    "pre-push"
    "pre-rebase"
    "prepare-commit-msg"
  ];

  # Stages where prek hooks should run
  prekStages = [
    "commit-msg"
    "post-checkout"
    "post-commit"
    "post-merge"
    "post-rewrite"
    "pre-commit"
    "pre-merge-commit"
    "pre-push"
    "pre-rebase"
    "prepare-commit-msg"
  ];

  # Stages where git-lfs hooks should run
  lfsStages = [
    "post-checkout"
    "post-commit"
    "post-merge"
    "pre-push"
  ];

  # Generate a thin wrapper for the area-owned Rust dispatcher.
  mkDispatcher =
    stage:
    pkgs.writeShellScript "git-hook-${stage}" ''
      exec ${dispatcher}/bin/git-hook-dispatcher ${pkgs.lib.escapeShellArg hooksDir} ${pkgs.lib.escapeShellArg stage} "$@"
    '';

  # Generate a prek .d/ hook wrapper for a specific stage.
  # Some stages require extra args from git that prek expects via specific
  # CLI flags. Mapping (verified against prek 0.2.17):
  #   commit-msg / prepare-commit-msg → --commit-msg-filename "$1"
  #   pre-rebase                       → --pre-rebase-upstream "$1"
  #                                     [--pre-rebase-branch "$2"] (optional)
  # Other stages don't require extra flags; prek accepts the remaining
  # positional args via `[HOOK|PROJECT]...` (which we don't pass).
  mkPrekHook =
    stage:
    let
      needsCommitMsg = builtins.elem stage [
        "commit-msg"
        "prepare-commit-msg"
      ];
      needsPreRebase = stage == "pre-rebase";
      extraArgs =
        if needsCommitMsg then
          ''--commit-msg-filename "$1"''
        else if needsPreRebase then
          # When rebasing the current branch, git passes $1 (upstream) only;
          # $2 (branch) is unset/empty. ''${2:+...} expands to the branch
          # arg only when $2 is non-empty.
          ''--pre-rebase-upstream "$1" ''${2:+--pre-rebase-branch "$2"}''
        else
          "";
    in
    pkgs.writeShellScript "prek-${stage}" (
      builtins.replaceStrings [ "@stage@" "@extraArgs@" ] [ (pkgs.lib.escapeShellArg stage) extraArgs ] (
        builtins.readFile ./git-hooks/prek-hook.sh
      )
    );

  # Generate an LFS .d/ hook wrapper for a specific stage
  mkLfsHook =
    stage:
    pkgs.writeShellScript "lfs-${stage}" ''
      command -v git-lfs >/dev/null 2>&1 || exit 0
      exec git lfs "${stage}" "$@"
    '';

  # Build xdg.configFile entries for dispatcher scripts
  dispatcherFiles = builtins.listToAttrs (
    map (stage: {
      name = "git/hooks/${stage}";
      value = {
        source = mkDispatcher stage;
        executable = true;
      };
    }) allStages
  );

  # Build xdg.configFile entries for prek .d/ hooks
  prekFiles = builtins.listToAttrs (
    map (stage: {
      name = "git/hooks/${stage}.d/01-prek";
      value = {
        source = mkPrekHook stage;
        executable = true;
      };
    }) prekStages
  );

  # Build xdg.configFile entries for LFS .d/ hooks
  lfsFiles = builtins.listToAttrs (
    map (stage: {
      name = "git/hooks/${stage}.d/01-lfs";
      value = {
        source = mkLfsHook stage;
        executable = true;
      };
    }) lfsStages
  );
in
{
  home.packages = with pkgs; [
    commitlint-rs
    prek
  ];

  programs.git.settings.core.hooksPath = hooksDir;

  xdg.configFile = {
    # commitlint only runs on commit-msg stage
    "git/hooks/commit-msg.d/00-commitlint" = {
      source = ./git-hooks/hooks.d/commitlint;
      executable = true;
    };
  }
  // dispatcherFiles
  // prekFiles
  // lfsFiles;
}
