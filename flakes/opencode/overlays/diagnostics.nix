# OpenCode diagnostics packages: RTK and the vendored Node dependency tree
# used by the cost-report and nono-audit CLIs.
final: _prev: {
  # RTK (Rust Token Killer) from rtk-ai/rtk. Built from source to avoid
  # upstream CI telemetry compile variables injected into official release
  # assets. crates.io name "rtk" resolves to an unrelated package; always
  # fetch from the rtk-ai/rtk GitHub source.
  rtk = final.rustPlatform.buildRustPackage rec {
    pname = "rtk";
    version = "0.40.0";

    src = final.fetchFromGitHub {
      owner = "rtk-ai";
      repo = "rtk";
      tag = "v${version}";
      hash = "sha256-xWHIOZRpSyyOPQe/db9dxoODcnheBlpXrnKET010vVg=";
    };

    cargoHash = "sha256-DJazpSx1FCt9pjFjqsoL3MLEQLdFvLwEj3UsP0aYHmc=";

    # rusqlite links the system library; nixpkgs 26.11 no longer provides
    # it transitively.
    buildInputs = [ final.sqlite ];

    # Upstream tests exercise network services and real session data.
    # Skip in Nix sandbox builds.
    doCheck = false;

    meta = {
      description = "High-performance CLI proxy to minimize LLM token consumption";
      homepage = "https://github.com/rtk-ai/rtk";
      license = final.lib.licenses.mit;
      mainProgram = "rtk";
      platforms = final.lib.platforms.unix;
    };
  };

  # Vendored Node dependency tree for the `opencode-cost-diagnosis` CLI
  # (spec `opencode-cost-diagnosis`, design Technology Stack). The diagnostic
  # is a Node script that needs `require()`-able copies of `better-sqlite3`
  # (to read the opencode SQLite databases) and `tiktoken` (WASM tokenizer
  # used for proportional splits of uncached input). Its native SQLite
  # dependency is independent of the Obsidian importer's pure-JavaScript
  # js-yaml tree.
  #
  # Layout uses a hand-written `package.json` pinning the two top-level deps
  # and a generated `package-lock.json` (produced via `npm install
  # --package-lock-only` and committed) in a sibling subdir. `buildNpmPackage`
  # + `importNpmLock` run `npm ci` offline against the vendored lock, and the
  # better-sqlite3 postinstall compiles its native binding from source (the
  # bundled `prebuild-install` would otherwise try to fetch a prebuilt binary
  # from GitHub, which the Nix sandbox forbids). `tiktoken` ships a `.wasm`
  # blob and needs no native compilation, but the same build invocation
  # handles both via the single lockfile.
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
