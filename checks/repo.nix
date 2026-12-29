# Root-only repository checks: formatting, canonical hooks, dependency age,
# guest devshell, and workflow validation. `flake.nix` keeps the selectors and
# passes every input explicitly so the moved bodies keep their original
# sources, package set, and gates.
{
  pkgs,
  system,
  self,
  src,
  fabroSrc,
  treefmtEval,
  gitHooks,
  fabroOverlay,
  nixtest,
}:
{
  formatting = treefmtEval.config.build.check self;

  nixtest-conformance = import ./nixtest-conformance.nix { inherit pkgs nixtest; };

  pre-commit-check = gitHooks.lib.${system}.run {
    inherit src;
    package = pkgs.prek;

    hooks = {
      # Formatting
      nixfmt.enable = true;

      # Linters
      statix = {
        enable = true;
        settings.config = "./.statix.toml";
      };

      deadnix.enable = true;

      markdownlint = {
        enable = true;
        files = "^\\.fabro/.*\\.md$";
        settings.configuration = {
          # Workflow prompts are templates with intentional long lines,
          # unspaced heading interpolations, continued list numbering,
          # inline HTML in {{ ... }} interpolations, and padded code
          # spans. Lint everything else.
          MD013 = false;
          MD018 = false;
          MD029 = false;
          MD031 = false;
          MD033 = false;
          MD038 = false;
        };
      };

      shellcheck = {
        enable = true;
        files = "^scripts/(hephaestus-update|talos-update|pin-workflow-versions)\\.sh$";
      };

      shfmt = {
        enable = true;
        files = "^scripts/(hephaestus-update|talos-update|pin-workflow-versions)\\.sh$";
        settings = {
          language-dialect = "bash";
          indent = 2;
        };
      };

      gitleaks = {
        enable = true;
        name = "gitleaks";
        # git-hooks.nix already appends
        # `git --pre-commit --redact --staged --verbose` as args.
        entry = "${pkgs.gitleaks}/bin/gitleaks";
        language = "system";
        pass_filenames = false;
      };

      dependency-cooldown = {
        enable = true;
        name = "dependency-cooldown";
        entry = "${pkgs.python3}/bin/python3 tests/dependency-cooldown/cooldown.test.py";
        language = "system";
        pass_filenames = false;
      };

      flake-checker = {
        enable = true;
        # flake-checker 0.2.11 (shipped by both nixpkgs 25.11 and
        # 26.05) carries a baked-in allowlist of "supported" nixpkgs
        # branches that predates 26.05, so it false-flags the
        # nixpkgs-26.05-darwin input as unsupported and fails the hook.
        # Disable ONLY that sub-check via its env toggle, and relax the
        # built-in 30-day outdated-input threshold to 90 days via CEL
        # while retaining the owner check. Drop this override once a
        # flake-checker that recognizes 26.05 lands in nixpkgs.
        entry = pkgs.lib.mkForce "${pkgs.writeShellScript "flake-checker-skip-supported" ''
          export NIX_FLAKE_CHECKER_CHECK_SUPPORTED=false
          exec ${pkgs.flake-checker}/bin/flake-checker -f -c 'numDaysOld < 90 && owner == "NixOS"' "$@"
        ''}";
      };

      # GitHub CI enforces this from the PR event payload; locally, use gh
      # only when the current branch has an open PR.
      pr-commit-count = {
        enable = true;
        name = "PR must contain at most one commit";
        entry = "${pkgs.writeShellScript "pr-commit-count" ''
          if [ "''${GITHUB_ACTIONS:-}" = true ]; then
            exit 0
          fi
          branch=$(git branch --show-current)
          pr=$(${pkgs.gh}/bin/gh pr list --head "$branch" --state open --json number --jq '.[0].number // empty')
          [ -z "$pr" ] && exit 0
          commits=$(${pkgs.gh}/bin/gh pr view "$pr" --json commits --jq '.commits | length')
          if [ "$commits" -gt 1 ]; then
            echo "PR #$pr contains $commits commits; squash or rebase it to one commit." >&2
            exit 1
          fi
        ''}";
        language = "system";
        pass_filenames = false;
        always_run = true;
      };

      # Custom guards
      no-tmp-paths = {
        enable = true;
        name = "No /tmp/ paths in nix files";
        entry = "${pkgs.gnugrep}/bin/grep -rn '/tmp/' --include='*.nix'";
        language = "system";
        files = "\\.nix$";
        pass_filenames = false;
      };

      no-builtins-fetch = {
        enable = true;
        # Keep the generated hook name stable without spelling the guarded
        # literal in a file the hook itself scans (it excludes only flake.nix).
        name = "No builtins." + "fetchGit/fetchTarball";
        entry = "${pkgs.bash}/bin/bash -c '${pkgs.gnugrep}/bin/grep -rn \"builtins\\.fetchGit\\|builtins\\.fetchTarball\\|builtins\\.fetchurl\" --include=\"*.nix\" --exclude=flake.nix && exit 1 || exit 0'";
        language = "system";
        pass_filenames = false;
      };

      no-hardcoded-users = {
        enable = true;
        name = "No hardcoded /Users/ in module code";
        entry = "${pkgs.bash}/bin/bash -c '${pkgs.gnugrep}/bin/grep -rn \"/Users/\" --include=\"*.nix\" --exclude=flake.nix | ${pkgs.gnugrep}/bin/grep -v \"\\$\\{\" && exit 1 || exit 0'";
        language = "system";
        pass_filenames = false;
      };
    };
  };

  # Dependency-release cooldown policy (issue #241): every package
  # manager in use here must refuse versions published less than seven
  # days ago. The test is offline and reads the manifests, the
  # per-project npm configs, `uv.toml`, and `.github/dependabot.yml`
  # (the only release-age control Cargo, Go, Nix, and Actions have).
  dependency-cooldown =
    pkgs.runCommand "dependency-cooldown"
      {
        nativeBuildInputs = [ pkgs.python3 ];
      }
      ''
        export HOME=$(mktemp -d)
        cp -R ${src} source
        chmod -R u+w source
        cd source
        python3 tests/dependency-cooldown/cooldown.test.py
        touch $out
      '';

  # Regression gate for the aarch64-linux dev shell: `nix develop` on
  # the fabro VM must expose prek (the canonical hooks) and the pinned
  # fabro CLI (`fabro validate`), or Kiro/oneshot runs are blocked.
  aarch64-linux-devshell =
    let
      inputNames = map (p: p.name or "") self.devShells.aarch64-linux.default.buildInputs;
      hasPackage = prefix: pkgs.lib.any (name: pkgs.lib.hasPrefix prefix name) inputNames;
      missing = builtins.filter (p: !(hasPackage p)) [
        "prek-"
        "fabro-"
      ];
    in
    assert pkgs.lib.assertMsg (missing == [ ])
      "aarch64-linux-devshell: `nix develop` is missing [ ${pkgs.lib.concatStringsSep ", " missing} ]; the fabro guest cannot run prek or fabro validate.";
    pkgs.runCommand "aarch64-linux-devshell" { } ''
      touch $out
    '';

  # Agent workflows inherit the runner's deepseek-v4.1-flash default;
  # ensure a saturated OpenCode Go cell fails over to the
  # ChatGPT-backed gpt-6-luna target instead of ending the run. The
  # same offline check also runs the workflow graph and prompt tests.
  fabro-workflows-model-fallbacks =
    let
      inherit (import ../flakes/litellm/catalog.nix { inherit (pkgs) lib; }) catalog;
      fabroWorkflows = pkgs.callPackage ../flakes/fabro/scripts/fabro-workflows/package.nix { };
    in
    pkgs.runCommand "fabro-workflows-model-fallbacks"
      {
        nativeBuildInputs = [
          fabroWorkflows
          pkgs.git
          pkgs.python3
        ];
        FABRO_MODEL_CATALOG_FILE = "${pkgs.writeText "litellm-model-catalog.json" (
          builtins.toJSON catalog
        )}";
      }
      ''
        export HOME=$(mktemp -d)
        cp -R ${src} source
        chmod -R u+w source
        cd source
        python3 tests/fabro-workflows/model-fallbacks.test.py
        python3 tests/fabro-workflows/oneshot-check-selection.test.py
        python3 tests/dispatch/goal-gates.test.py
        touch $out
      '';

  # Offline parse/validate of every committed workflow package. The pinned
  # fabro overlay ships artifacts for aarch64-darwin and aarch64-linux; the
  # x86_64 systems keep the check absent rather than failing evaluation.
  fabro-workflows-validate =
    let
      inherit ((pkgs.extend fabroOverlay)) fabro;
    in
    pkgs.runCommand "fabro-workflows-validate" { nativeBuildInputs = [ fabro ]; } ''
      export HOME=$(mktemp -d)
      cp -R ${fabroSrc} .fabro
      chmod -R u+w .fabro
      for workflow in .fabro/workflows/*/workflow.fabro; do
        fabro validate --quiet --no-upgrade-check "$workflow"
      done
      touch $out
    '';
}
