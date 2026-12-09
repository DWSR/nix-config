{
  pkgs,
  nixpkgs,
  overlay,
  upstreamVersion,
  system,
  ...
}:
let
  inherit (pkgs) lib;

  package = pkgs.agentmemory;
  engine = pkgs.iii-engine;
  obsidian = pkgs.obsidian-importer-deps;

  linuxGateRejected =
    !(builtins.tryEval (
      builtins.seq
        (import nixpkgs {
          system = "aarch64-linux";
          config.allowUnfree = true;
          overlays = [ overlay ];
        }).iii-engine
        true
    )).success;

  infixChecks =
    contents: needles:
    builtins.listToAttrs (
      map (needle: {
        name = needle;
        value = lib.hasInfix needle contents;
      }) needles
    );

  expectedInfixChecks =
    needles:
    builtins.listToAttrs (
      map (needle: {
        name = needle;
        value = true;
      }) needles
    );

  dependencyManifest = builtins.fromJSON (builtins.readFile ../../pkgs/agentmemory-deps/package.json);
  dependencyLock = builtins.fromJSON (
    builtins.readFile ../../pkgs/agentmemory-deps/package-lock.json
  );

  requiredFiles = [
    "dist/"
    "plugin/"
    "integrations/"
    "iii-config.yaml"
    "iii-config.docker.yaml"
    "docker-compose.yml"
    ".env.example"
    "LICENSE"
    "README.md"
    "AGENTS.md"
  ];

  lockRootKeys = [
    "dependencies"
    "optionalDependencies"
    "devDependencies"
    "engines"
    "bin"
  ];

  lockRoot = dependencyLock.packages."";
  lockRootMatches = {
    name = lockRoot.name == dependencyManifest.name;
    version = lockRoot.version == dependencyManifest.version;
    license = lockRoot.license == dependencyManifest.license;
    fields = builtins.listToAttrs (
      map (key: {
        name = key;
        value = (lockRoot.${key} or null) == (dependencyManifest.${key} or null);
      }) lockRootKeys
    );
  };

  dependencyActual = {
    manifest = {
      inherit (dependencyManifest)
        name
        version
        type
        license
        ;
      repositoryUrl = dependencyManifest.repository.url;
      iiiSdk = dependencyManifest.dependencies."iii-sdk";
      missingFiles = builtins.filter (file: !(lib.elem file dependencyManifest.files)) requiredFiles;
    };
    inherit (dependencyLock) lockfileVersion;
    inherit lockRootMatches;
    iiiSdkVersion = dependencyLock.packages."node_modules/iii-sdk".version;
  };

  dependencyExpected = {
    manifest = {
      name = "@agentmemory/agentmemory";
      version = "0.9.29";
      type = "module";
      license = "Apache-2.0";
      repositoryUrl = "https://github.com/DWSR/agentmemory";
      iiiSdk = "0.27.1";
      missingFiles = [ ];
    };
    lockfileVersion = 3;
    lockRootMatches = {
      name = true;
      version = true;
      license = true;
      fields = builtins.listToAttrs (
        map (key: {
          name = key;
          value = true;
        }) lockRootKeys
      );
    };
    iiiSdkVersion = "0.27.1";
  };

  agentmemoryOverlaySource = builtins.readFile ../../pkgs/agentmemory.nix;

  agentmemoryOverlayNeedles = [
    "agentmemory ="
    ".overrideAttrs"
    "./agentmemory-deps/package.json"
    "./agentmemory-deps/package-lock.json"
    "npmDeps = final.importNpmLock"
    "npmConfigHook = final.importNpmLock.npmConfigHook"
    ''(input.name or "") != "npm-config-hook"''
  ];

  packageMetadata = {
    inherit (package)
      pname
      version
      sourceRevision
      iiiVersion
      iiiRevision
      ;
    inherit upstreamVersion;
    patches = map (patch: builtins.baseNameOf (toString patch)) package.patches;
    npmDepsNameMatches =
      builtins.match ".*agentmemory-agentmemory-0\\.9\\.29.*" package.npmDeps.name != null;
    npmConfigHookName = package.npmConfigHook.name;
    nativeBuildInputsIncludesNpmConfigHook = lib.elem "npm-config-hook" (
      map (input: input.name or "") package.nativeBuildInputs
    );
  };

  runtimeActual = {
    overlayPatterns = infixChecks agentmemoryOverlaySource agentmemoryOverlayNeedles;
    packages = packageMetadata;
  };

  runtimeExpected = {
    overlayPatterns = expectedInfixChecks agentmemoryOverlayNeedles;
    packages = {
      pname = "agentmemory";
      version = upstreamVersion;
      sourceRevision = "0d9306db408b1243a5b27dfa0d0c3c2790d9f6a6";
      iiiVersion = "0.11.5";
      iiiRevision = "iii/v0.11.5";
      inherit upstreamVersion;
      patches = [
        "opencode-capture.patch"
        "opencode-cache-stability.patch"
        "bm25-index-cap.patch"
        "disable-otel.patch"
      ];
      npmDepsNameMatches = true;
      npmConfigHookName = "npm-config-hook";
      nativeBuildInputsIncludesNpmConfigHook = true;
    };
  };

  iiiOverlaySource = builtins.readFile ../../pkgs/iii-engine.nix;

  iiiOverlayNeedles = [
    "iii-engine = iiiEngine"
    ''pname = "iii-engine"''
    ''iiiVersion = "0.11.5"''
    "iii-aarch64-apple-darwin"
    "iii-x86_64-apple-darwin"
    "Unsupported iii-engine system"
  ];

  iiiActual = {
    overlayPatterns = infixChecks iiiOverlaySource iiiOverlayNeedles;
    forbidsBuildNpmPackage = !(lib.hasInfix "buildNpmPackage" iiiOverlaySource);
    forbidsAgentmemoryAssignment = !(lib.hasInfix "agentmemory =" iiiOverlaySource);
    engine = {
      inherit (engine)
        pname
        version
        sourceRevision
        system
        ;
      platforms = lib.sort (a: b: a < b) (engine.meta.platforms or [ ]);
      sourceUrl = builtins.head engine.src.urls;
      inherit linuxGateRejected;
    };
  };

  iiiExpected = {
    overlayPatterns = expectedInfixChecks iiiOverlayNeedles;
    forbidsBuildNpmPackage = true;
    forbidsAgentmemoryAssignment = true;
    engine = {
      pname = "iii-engine";
      version = "0.11.5";
      sourceRevision = "iii/v0.11.5";
      inherit system;
      platforms = [
        "aarch64-darwin"
        "x86_64-darwin"
      ];
      sourceUrl =
        if system == "aarch64-darwin" then
          "https://github.com/iii-hq/iii/releases/download/iii/v0.11.5/iii-aarch64-apple-darwin.tar.gz"
        else
          "https://github.com/iii-hq/iii/releases/download/iii/v0.11.5/iii-x86_64-apple-darwin.tar.gz";
      linuxGateRejected = true;
    };
  };

  obsidianOverlaySource = builtins.readFile ../../pkgs/obsidian-importer-deps.nix;

  obsidianManifest = builtins.fromJSON (
    builtins.readFile ../../pkgs/obsidian-importer-deps/package.json
  );
  obsidianLock = builtins.fromJSON (
    builtins.readFile ../../pkgs/obsidian-importer-deps/package-lock.json
  );

  obsidianActual = {
    inherit (obsidianManifest) dependencies;
    lockDependenciesMatch = obsidianLock.packages."".dependencies == obsidianManifest.dependencies;
    lockPackages = lib.sort (a: b: a < b) (builtins.attrNames obsidianLock.packages);
    overlayPatterns = infixChecks obsidianOverlaySource [
      ''pname = "obsidian-importer-deps"''
      "buildNpmPackage"
    ];
    metadata = {
      inherit (obsidian) pname version;
      sourceDirectory = builtins.baseNameOf (toString obsidian.src);
    };
  };

  obsidianExpected = {
    dependencies = {
      "js-yaml" = "4.3.2";
    };
    lockDependenciesMatch = true;
    lockPackages = [
      ""
      "node_modules/argparse"
      "node_modules/js-yaml"
    ];
    overlayPatterns = expectedInfixChecks [
      ''pname = "obsidian-importer-deps"''
      "buildNpmPackage"
    ];
    metadata = {
      pname = "obsidian-importer-deps";
      version = "0.0.1";
      sourceDirectory = "obsidian-importer-deps";
    };
  };

  otelPatch = builtins.readFile ../../patches/disable-otel.patch;
  bm25Patch = builtins.readFile ../../patches/bm25-index-cap.patch;

  otelNeedles = [
    "enabled: false"
    "metrics_enabled: false"
    "logs_enabled: false"
  ];

  bm25Needles = [
    "AGENTMEMORY_BM25_MAX_ENTRIES"
    "AGENTMEMORY_BM25_PERSIST_MAX_ENTRIES"
    "this.entries.size >= this.maxEntries"
    "persistence limit"
    "evicts the oldest entries"
  ];

  patchActual = {
    otel = infixChecks otelPatch otelNeedles;
    bm25 = infixChecks bm25Patch bm25Needles;
  };

  patchExpected = {
    otel = expectedInfixChecks otelNeedles;
    bm25 = expectedInfixChecks bm25Needles;
  };
in
{
  suites."agentmemory/package-contract".tests = [
    {
      name = "dependency manifest and lock retain the selected upstream package contract";
      type = "unit";
      expected = dependencyExpected;
      actual = dependencyActual;
    }
    {
      name = "the runtime overlay keeps the patched source, npm tree, and passthru metadata";
      type = "unit";
      expected = runtimeExpected;
      actual = runtimeActual;
    }
    {
      name = "iii-engine keeps its Darwin-only 0.11.5 pin and platform gate";
      type = "unit";
      expected = iiiExpected;
      actual = iiiActual;
    }
    {
      name = "the obsidian importer dependency tree stays independent and vendored";
      type = "unit";
      expected = obsidianExpected;
      actual = obsidianActual;
    }
    {
      name = "the runtime patch keeps iii exporters disabled and BM25 bounds enforced";
      type = "unit";
      expected = patchExpected;
      actual = patchActual;
    }
  ];
}
