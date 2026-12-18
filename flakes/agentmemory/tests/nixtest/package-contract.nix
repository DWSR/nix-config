{
  pkgs,
  nixpkgs,
  overlay,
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
      inherit (dependencyManifest) name type license;
      repositoryUrl = dependencyManifest.repository.url;
      missingFiles = builtins.filter (file: !(lib.elem file dependencyManifest.files)) requiredFiles;
      packageVersionMatchesManifest = package.version == dependencyManifest.version;
      iiiSdkMatchesLock =
        dependencyManifest.dependencies."iii-sdk" == dependencyLock.packages."node_modules/iii-sdk".version;
      iiiSdkMatchesEngine = dependencyManifest.dependencies."iii-sdk" == engine.version;
    };
    inherit (dependencyLock) lockfileVersion;
    inherit lockRootMatches;
    iiiSdkMatchesLock = dependencyLock.packages."node_modules/iii-sdk".version == engine.version;
  };

  dependencyExpected = {
    manifest = {
      name = "@agentmemory/agentmemory";
      type = "module";
      license = "Apache-2.0";
      repositoryUrl = "https://github.com/DWSR/agentmemory";
      missingFiles = [ ];
      packageVersionMatchesManifest = true;
      iiiSdkMatchesLock = true;
      iiiSdkMatchesEngine = true;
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
    iiiSdkMatchesLock = true;
  };

  packageMetadata = {
    inherit (package)
      pname
      version
      sourceRevision
      iiiVersion
      iiiRevision
      ;
    packageVersionMatchesManifest = package.version == dependencyManifest.version;
    packageVersionMatchesUpstream = package.version == dependencyManifest.version;
    iiiVersionMatchesEngine = package.iiiVersion == engine.version;
    iiiRevisionMatchesEngine = package.iiiRevision == engine.passthru.sourceRevision;
    patches = map (patch: builtins.baseNameOf (toString patch)) package.patches;
  };

  runtimeActual = {
    packages = packageMetadata;
  };
  runtimeExpected = {
    packages = {
      pname = "agentmemory";
      inherit (dependencyManifest) version;
      inherit (package) sourceRevision;
      iiiVersion = engine.version;
      iiiRevision = engine.passthru.sourceRevision;
      packageVersionMatchesManifest = true;
      packageVersionMatchesUpstream = true;
      iiiVersionMatchesEngine = true;
      iiiRevisionMatchesEngine = true;
      patches = [
        "bm25-index-cap.patch"
        "disable-otel.patch"
      ];
    };
  };

  iiiActual = {
    engine = {
      inherit (engine)
        pname
        version
        sourceRevision
        system
        ;
      platforms = lib.sort (a: b: a < b) (engine.meta.platforms or [ ]);
      sourceUrl = builtins.head engine.src.urls;
      sourceUrlMatchesRelease =
        builtins.head engine.src.urls
        == "https://github.com/iii-hq/iii/releases/download/${engine.sourceRevision}/iii-aarch64-apple-darwin.tar.gz";
      inherit linuxGateRejected;
    };
  };

  iiiExpected = {
    engine = {
      pname = "iii-engine";
      inherit (engine) version;
      sourceRevision = "iii/v${engine.version}";
      inherit system;
      platforms = [ "aarch64-darwin" ];
      sourceUrl = builtins.head engine.src.urls;
      sourceUrlMatchesRelease = true;
      linuxGateRejected = true;
    };
  };

  obsidianManifest = builtins.fromJSON (
    builtins.readFile ../../pkgs/obsidian-importer-deps/package.json
  );
  obsidianLock = builtins.fromJSON (
    builtins.readFile ../../pkgs/obsidian-importer-deps/package-lock.json
  );

  obsidianActual = {
    lockDependenciesMatch = obsidianLock.packages."".dependencies == obsidianManifest.dependencies;
    lockPackagesMatchManifest = builtins.all (
      name:
      obsidianLock.packages ? "node_modules/${name}"
      && obsidianLock.packages."node_modules/${name}".version == obsidianManifest.dependencies.${name}
    ) (builtins.attrNames obsidianManifest.dependencies);
    metadata = {
      inherit (obsidian) pname version;
      sourceDirectory = builtins.baseNameOf (toString obsidian.src);
    };
  };

  obsidianExpected = {
    lockDependenciesMatch = true;
    lockPackagesMatchManifest = true;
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
      name = "iii-engine keeps its Darwin-only pin and platform gate";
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
