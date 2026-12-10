final: _prev: {
  # kiro-spec: Rust CLI for listing, validating, and mutating Kiro spec
  # task documents. Built from the in-repo crate; `doCheck` runs its test
  # suite offline (the corpus test is skipped when KIRO_SPEC_CORPUS is unset).
  kiro-spec = final.rustPlatform.buildRustPackage {
    pname = "kiro-spec";
    version = "0.1.0";

    src = final.lib.cleanSource ../scripts/kiro-spec;
    cargoLock.lockFile = ../scripts/kiro-spec/Cargo.lock;

    doCheck = true;

    meta = {
      description = "CLI for listing, validating, and mutating Kiro spec task documents";
      mainProgram = "kiro-spec";
      platforms = final.lib.platforms.unix;
    };
  };

  # cc-sdd: Kiro-style spec-driven development scaffolder (gotalab/cc-sdd, MIT).
  # Provides 17 `kiro-*` skills for OpenCode + project-local templates and
  # steering. Distributed on npm with a pre-built `dist/` and zero runtime
  # dependencies, so we install the published tarball directly via fetchurl
  # rather than building from source — no buildNpmPackage / lockfile dance
  # required. Bumps: update `version`, refresh `src.hash` (sha512 from npm
  # registry's `dist.integrity` field), and re-eval; the templates+skills
  # tree is rebuilt by the cc-sdd-skills derivation below.
  cc-sdd =
    let
      version = "3.1.0";
    in
    final.stdenv.mkDerivation {
      pname = "cc-sdd";
      inherit version;

      src = final.fetchurl {
        url = "https://registry.npmjs.org/cc-sdd/-/cc-sdd-${version}.tgz";
        # sha512 from `npm view cc-sdd@${version} dist.integrity`.
        hash = "sha512-4G9zOhWui/ajyQmqp+yJzTcuLr+TK32hNqG6uey5J5oTc4HDxPuxWvV6YLViXthesE/wGV60IfTaF6yxL45igQ==";
      };

      nativeBuildInputs = [ final.makeWrapper ];

      # The npm tarball expands to `package/` containing dist/, templates/,
      # package.json, README.md. Lay it out under $out/lib/cc-sdd and wrap
      # bin/cc-sdd with the Nix nodejs so the CLI can be invoked outside any
      # pre-existing Node.js environment.
      installPhase = ''
        runHook preInstall

        mkdir -p $out/lib/cc-sdd $out/bin
        cp -r dist templates package.json README.md $out/lib/cc-sdd/

        makeWrapper ${final.nodejs}/bin/node $out/bin/cc-sdd \
          --add-flags $out/lib/cc-sdd/dist/cli.js

        runHook postInstall
      '';

      meta = {
        description = "Kiro-style spec-driven development scaffolder for AI agents";
        homepage = "https://github.com/gotalab/cc-sdd";
        license = final.lib.licenses.mit;
        mainProgram = "cc-sdd";
        platforms = final.lib.platforms.unix;
      };
    };

  # cc-sdd-skills: materialised tree of cc-sdd's OpenCode skills + Kiro
  # settings, produced by running `cc-sdd --opencode-skills --yes` inside the
  # Nix sandbox. Splits the output into:
  #   $out/skills        — 17 kiro-* skill directories (consumed globally
  #                        by xdg.configFile."opencode/skills/<name>")
  #   $out/kiro-settings — templates/, steering/, steering-custom/ trees
  #                        (consumed per-project by the cc-sdd-init helper
  #                        which copies them into <cwd>/.kiro/settings/)
  #   $out/agents-md     — the bundled AGENTS.md quickstart, concatenated
  #                        into programs.opencode.rules in a later commit
  #
  # Cached by Nix; only rebuilds when cc-sdd's version or hash changes.
  cc-sdd-skills =
    final.runCommand "cc-sdd-skills-${final.cc-sdd.version}"
      {
        nativeBuildInputs = [ final.cc-sdd ];
        passthru = {
          inherit (final.cc-sdd) version;
        };
      }
      ''
        # cc-sdd writes to the cwd, so give it a writable workdir. HOME must
        # also be writable because the wrapped node binary may try to create
        # config files (e.g. npm cache) on first invocation.
        export HOME=$(mktemp -d)
        workdir=$(mktemp -d)
        cd "$workdir"

        # --opencode-skills: select the OpenCode skills agent layout.
        # --lang en        : English templates.
        # --yes            : non-interactive; treat all overwrite prompts as force.
        # --overwrite force: belt-and-braces, mirrors the --yes behaviour
        #                    explicitly so a Nix sandbox without a TTY cannot
        #                    silently fall back to the documented `skip` mode.
        cc-sdd --opencode-skills --lang en --yes --overwrite force

        mkdir -p $out
        cp -r .opencode/skills $out/skills
        cp -r .kiro/settings   $out/kiro-settings
        cp    AGENTS.md        $out/agents-md
      '';
}
