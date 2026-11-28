# Transitional foreign-dependency overlay.
#
# These two vendored Node trees are consumed by root AgentMemory/OpenCode
# scripts, not by the MCP package surface. They keep their original attribute
# names and derivations here until their consumers move to their own area.
final: _prev: {
  # js-yaml for the managed Obsidian-to-AgentMemory importer. Keep its
  # vendored Node dependency tree independent of other SQLite consumers.
  obsidian-importer-deps = final.buildNpmPackage {
    pname = "obsidian-importer-deps";
    version = "0.0.1";
    nodejs = final.nodejs_22;

    src = ./obsidian-importer-deps;

    npmDeps = final.importNpmLock { npmRoot = ./obsidian-importer-deps; };
    inherit
      (final.callPackage (final.path + "/pkgs/build-support/node/import-npm-lock/hooks") {
        nodejs = final.nodejs_22;
      })
      npmConfigHook
      ;
    dontNpmBuild = true;

    # The default `buildNpmPackage` install phase assumes the package
    # ships a `bin` field and copies the project under
    # `$out/lib/node_modules/<pname>/`. We just want a flat
    # `node_modules` tree the importer script can `require()` from,
    # so we override the install phase and copy the resolved
    # `node_modules/` contents straight into `$out/lib/node_modules/`.
    installPhase = ''
      runHook preInstall
      mkdir -p $out/lib/node_modules
      cp -R node_modules/. $out/lib/node_modules/
      runHook postInstall
    '';

    meta = with final.lib; {
      description = "Vendored js-yaml for the Obsidian-to-AgentMemory importer";
      platforms = platforms.darwin ++ platforms.linux;
    };
  };

  # Vendored Node dependency tree for the `opencode-cost-diagnosis`
  # CLI (spec `opencode-cost-diagnosis`, design Technology Stack). The
  # diagnostic is a Node script that needs `require()`-able copies of
  # `better-sqlite3` (to read the opencode SQLite databases) and
  # `tiktoken` (WASM tokenizer used for proportional splits of
  # uncached input). Its native SQLite dependency is independent of
  # the Obsidian importer's pure-JavaScript js-yaml tree.
  #
  # Layout uses a hand-written
  # `package.json` pinning the two top-level deps and a generated
  # `package-lock.json` (produced via `npm install --package-lock-only`
  # and committed) live in a sibling subdir
  # `overlays/opencode-cost-diagnosis-deps/`. `buildNpmPackage` +
  # `importNpmLock` run `npm ci` offline against the vendored lock,
  # and the better-sqlite3 postinstall compiles its native binding
  # from source (the bundled `prebuild-install` would otherwise try
  # to fetch a prebuilt binary from GitHub, which the Nix sandbox
  # forbids). `tiktoken` ships a `.wasm` blob and needs no native
  # compilation, but the same build invocation handles both via the
  # single lockfile.
  opencode-cost-diagnosis-deps = final.buildNpmPackage {
    pname = "opencode-cost-diagnosis-deps";
    version = "0.0.1";
    # Node 24.19.0 aborts while finalizing better-sqlite3 v12 statements.
    # Build the native binding for the Node 22 runtime used by its consumers.
    nodejs = final.nodejs_22;

    src = ./opencode-cost-diagnosis-deps;

    npmDeps = final.importNpmLock { npmRoot = ./opencode-cost-diagnosis-deps; };
    inherit
      (final.callPackage (final.path + "/pkgs/build-support/node/import-npm-lock/hooks") {
        nodejs = final.nodejs_22;
      })
      npmConfigHook
      ;
    dontNpmBuild = true;

    # npmConfigHook installs the native dependency during configurePhase.
    env.npm_config_build_from_source = "true";
    env.npm_config_nodedir = final.nodejs_22;

    nativeBuildInputs = [
      final.nodejs_22
      final.python3
    ]
    ++ final.lib.optionals final.stdenv.hostPlatform.isDarwin [
      # better-sqlite3's bundled SQLite amalgamation needs the darwin
      # libtool (cctools) to link the static archive; the default
      # stdenv on darwin does not put it on PATH.
      final.cctools
    ];

    # The default `buildNpmPackage` install phase assumes the package
    # ships a `bin` field and copies the project under
    # `$out/lib/node_modules/<pname>/`. We just want a flat
    # `node_modules` tree the diagnostic script can `require()` from
    # via `NODE_PATH`, so we override the install phase and copy the
    # resolved `node_modules/` contents straight into
    # `$out/lib/node_modules/`.
    installPhase = ''
      runHook preInstall
      mkdir -p $out/lib/node_modules
      cp -R node_modules/. $out/lib/node_modules/
      runHook postInstall
    '';

    meta = with final.lib; {
      description = "Vendored Node deps (better-sqlite3 + tiktoken) for the opencode-cost-diagnosis CLI";
      license = licenses.mit;
      platforms = platforms.darwin ++ platforms.linux;
    };
  };

}
