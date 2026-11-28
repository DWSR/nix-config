# Repository dev shells. The default shell carries the canonical git-hooks
# packages and symlinks the generated `.pre-commit-config.yaml` into the
# checkout for the globally installed hooks, so `nix develop -c prek run
# --all-files` uses the same configuration as the `pre-commit-check` check.
{
  pkgs,
  system,
  checks,
  fabroSystems,
  fabroOverlay,
}:
let
  preCommitCheck = checks.pre-commit-check;
  # The generated .pre-commit-config.yaml nix store path
  preCommitConfig = preCommitCheck.config.configFile;
  sopsNixSudo = pkgs.writeShellApplication {
    name = "sops-nix-sudo";
    text = ''
      exec /usr/bin/sudo SOPS_AGE_KEY_FILE=/var/lib/sops-nix/key.txt ${pkgs.sops}/bin/sops "$@"
    '';
  };
  # The upstream fabro release ships aarch64-darwin and aarch64-linux
  # artifacts (flakes/fabro/overlays/fabro.nix). Provide it on both so the dev
  # shell can run `fabro validate` on the fabro Lima guest; the
  # x86_64 systems keep an evaluable shell without the CLI.
  fabroPackages =
    if builtins.elem system fabroSystems then
      [
        (pkgs.extend fabroOverlay).fabro
      ]
    else
      [ ];
in
{
  default = pkgs.mkShell {
    buildInputs =
      preCommitCheck.enabledPackages
      ++ fabroPackages
      ++ [
        pkgs.graphviz
        pkgs.jq
        pkgs.markdownlint-cli
        pkgs.nodejs
        # Run the git-hooks-generated config directly in this shell,
        # e.g. `nix develop -c prek run --all-files`, which is what CI
        # does. The shellHook above only symlinks the config for the
        # globally installed hooks.
        pkgs.prek
        pkgs.shellcheck
        pkgs.shfmt
        # Available in-shell so operators can decrypt/edit secrets/*.yaml
        # with the root-owned sops-nix age key. The wrapper invokes the
        # pinned sops binary under sudo with SOPS_AGE_KEY_FILE set; see
        # secrets/README.md for the operator runbook.
        sopsNixSudo
      ];

    # Symlink .pre-commit-config.yaml for the global prek hook to find.
    # We do NOT run prek install — hooks are installed globally via
    # home-manager's git-hooks.nix module.
    shellHook = ''
      GIT_WC=$(${pkgs.git}/bin/git rev-parse --show-toplevel 2>/dev/null)
      if [ -n "$GIT_WC" ]; then
        config="${preCommitConfig}"
        if [ -e "$config" ]; then
          if ! readlink "''${GIT_WC}/.pre-commit-config.yaml" >/dev/null 2>&1 \
            || [ "$(readlink "''${GIT_WC}/.pre-commit-config.yaml")" != "$config" ]; then
            [ -L "''${GIT_WC}/.pre-commit-config.yaml" ] && unlink "''${GIT_WC}/.pre-commit-config.yaml"
            ln -s "$config" "''${GIT_WC}/.pre-commit-config.yaml"
          fi
        fi
      fi
    '';
  };
}
