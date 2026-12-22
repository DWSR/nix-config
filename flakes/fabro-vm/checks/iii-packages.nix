{
  pkgs,
  nixpkgs,
  iiiOverlay,
}:
let
  inherit (pkgs) lib;

  # Pure-evaluation package check for the pinned iii engine and worker
  # catalog (spec iii-engine-on-the-fabro-host, tasks 4.1 and 4.2;
  # requirements 1.1–1.7, 2.1–2.10, 7.1–7.4, 7.14, 7.15; design
  # "C2: Worker catalog", "C5: Verification", and "Testing Strategy →
  # Pure-evaluation package checks"). It instantiates the area overlay for
  # every supported system and asserts the engine metadata against the
  # tag-pinned artifact table in overlays/iii.nix and every worker's metadata
  # against the pinned manifest in overlays/iii-workers.nix, so a repointed or
  # floating fetch, a version bump, a platform change, a dropped or injected
  # worker, or a changed URL, hash, or binary fails evaluation. Nothing here
  # builds the engine or a worker, runs a binary, or fetches during
  # evaluation: the report embeds plain metadata only, and every
  # store-path-shaped string is stripped of its context so the check depends
  # on no derivation. The check deliberately does not import the Fabro VM host
  # or AgentMemory's iii-engine.
  systems = [
    "aarch64-linux"
    "aarch64-darwin"
    "x86_64-linux"
  ];

  # Expected engine metadata, mirroring the pinned source table in
  # overlays/iii.nix (task 1.1). Keep this table next to the assertions: the
  # check is the record that a bump must touch.
  expected = {
    version = "0.26.0";
    sourceRevision = "iii/v0.26.0";
    platforms = [
      "aarch64-darwin"
      "aarch64-linux"
      "x86_64-linux"
    ];
    workerCount = 73;
    sources = {
      "aarch64-linux" = {
        url = "https://github.com/iii-hq/iii/releases/download/iii/v0.26.0/iii-aarch64-unknown-linux-gnu.tar.gz";
        hash = "sha256-4u5E0es48OM30+d7O4YB2ib/G9k0zIpMhJubz0FKtAs=";
      };
      "aarch64-darwin" = {
        url = "https://github.com/iii-hq/iii/releases/download/iii/v0.26.0/iii-aarch64-apple-darwin.tar.gz";
        hash = "sha256-JzApagiuWEN1ey55E61ltigpAcmLlR28IwGODrQl4oU=";
      };
      "x86_64-linux" = {
        url = "https://github.com/iii-hq/iii/releases/download/iii/v0.26.0/iii-x86_64-unknown-linux-gnu.tar.gz";
        hash = "sha256-8kHNi84BOFGygl3UnXtsMXR2+gaMA5aI8wDv+lDQTAs=";
      };
    };
  };

  # The pinned manifest is the expected catalog: attribute names, versions,
  # per-target URLs and hashes, and archive binaries all come from this data
  # file, never from a network resolver.
  workerManifest = import ../overlays/iii-workers.nix;
  manifestWorkers = workerManifest.workers;
  manifestNames = builtins.attrNames manifestWorkers;
  manifestUrls = lib.unique (
    lib.concatLists (
      lib.mapAttrsToList (
        _: entry: lib.mapAttrsToList (_: target: target.url) entry.targets
      ) manifestWorkers
    )
  );

  # Every registry entry outside the official binary catalog (research.md §
  # "Worker registry facts"): binary workers missing a required target, the
  # eight official and four third-party bundles, the four engine-kind names,
  # and the executable.
  excludedNames = [
    "harness-e2e"
    "voice"
    "ios-simulator"
    "claude-code"
    "cursor"
    "onboarding"
    "opencode"
    "opengantry"
    "openwiki"
    "pi"
    "vscode"
    "audit-log"
    "hello-node"
    "hello-python"
    "tabstack"
    "configuration"
    "iii-observability"
    "iii-sandbox"
    "iii-worker-manager"
    "registry-cli"
  ];

  # Assert one cataloged worker on one system against its manifest entry, then
  # return the report line. Every message names the worker and the system.
  checkWorker =
    targetSystem: systemPkgs: name:
    let
      entry = manifestWorkers.${name};
      target = entry.targets.${targetSystem};
      workerSet = systemPkgs.iii-workers or { };
      worker = if builtins.hasAttr name workerSet then workerSet.${name} else null;
      workerVersion = worker.version or "";
      workerUrls = map builtins.unsafeDiscardStringContext (worker.src.urls or [ ]);
      workerHash = builtins.unsafeDiscardStringContext (worker.src.outputHash or "");
      workerBinary = worker.meta.mainProgram or "";
      workerPlatforms = lib.sort (a: b: a < b) (worker.meta.platforms or [ ]);
      workerEngineVersion = worker.passthru.iiiEngineVersion or "";
      unpinnedUrls = builtins.filter (url: !(builtins.elem url manifestUrls)) workerUrls;
    in
    assert lib.assertMsg (worker != null)
      "iii-packages: ${targetSystem} iii-workers.${name} is missing; every pinned manifest entry must be exposed as a package.";
    assert lib.assertMsg (workerVersion == entry.version)
      "iii-packages: ${targetSystem} iii-workers.${name}.version must be \"${entry.version}\", got \"${workerVersion}\".";
    assert lib.assertMsg (workerUrls == [ target.url ])
      "iii-packages: ${targetSystem} iii-workers.${name}.src.urls must be exactly [ ${target.url} ], got [ ${lib.concatStringsSep " " workerUrls} ].";
    assert lib.assertMsg (unpinnedUrls == [ ])
      "iii-packages: ${targetSystem} iii-workers.${name}.src.urls contains URLs absent from the pinned manifest: [ ${lib.concatStringsSep " " unpinnedUrls} ]; no worker may fall back to an unpinned download.";
    assert lib.assertMsg (workerHash == target.hash)
      "iii-packages: ${targetSystem} iii-workers.${name}.src.outputHash must be \"${target.hash}\", got \"${workerHash}\".";
    assert lib.assertMsg (workerBinary == entry.binary)
      "iii-packages: ${targetSystem} iii-workers.${name}.meta.mainProgram must be the archive binary \"${entry.binary}\", got \"${workerBinary}\".";
    assert lib.assertMsg (workerPlatforms == expected.platforms)
      "iii-packages: ${targetSystem} iii-workers.${name}.meta.platforms must be exactly [ ${lib.concatStringsSep " " expected.platforms} ], got [ ${lib.concatStringsSep " " workerPlatforms} ].";
    assert lib.assertMsg (workerEngineVersion == expected.version)
      "iii-packages: ${targetSystem} iii-workers.${name}.passthru.iiiEngineVersion must be \"${expected.version}\", got \"${workerEngineVersion}\".";
    "${targetSystem} iii-workers.${name}: version=${workerVersion}; src=${lib.concatStringsSep " " workerUrls}; hash=${workerHash}; binary=${workerBinary}; platforms=[ ${lib.concatStringsSep " " workerPlatforms} ]; iiiEngineVersion=${workerEngineVersion}";

  checkSystem =
    system:
    let
      systemPkgs = import nixpkgs {
        inherit system;
        overlays = [ iiiOverlay ];
      };
      engine = systemPkgs.iii;
      version = engine.version or "";
      sourceRevision = engine.passthru.sourceRevision or "";
      platforms = lib.sort (a: b: a < b) (engine.meta.platforms or [ ]);
      urls = map builtins.unsafeDiscardStringContext (engine.src.urls or [ ]);
      hash = builtins.unsafeDiscardStringContext (engine.src.outputHash or "");
      source = expected.sources.${system};
      workerSet = systemPkgs.iii-workers or { };
      workerNames = builtins.attrNames workerSet;
      missingWorkers = builtins.filter (name: !(builtins.elem name workerNames)) manifestNames;
      unexpectedWorkers = builtins.filter (name: !(builtins.elem name manifestNames)) workerNames;
      presentExcluded = builtins.filter (name: builtins.elem name workerNames) excludedNames;
    in
    assert lib.assertMsg (builtins.hasAttr "iii" systemPkgs)
      "iii-packages: ${system} pkgs.iii must be provided by the area overlay.";
    assert lib.assertMsg (builtins.hasAttr "iii-workers" systemPkgs)
      "iii-packages: ${system} pkgs.iii-workers must be provided by the area overlay.";
    assert lib.assertMsg (
      version == expected.version
    ) "iii-packages: ${system} iii.version must be \"${expected.version}\", got \"${version}\".";
    assert lib.assertMsg (sourceRevision == expected.sourceRevision)
      "iii-packages: ${system} iii.passthru.sourceRevision must be \"${expected.sourceRevision}\", got \"${sourceRevision}\".";
    assert lib.assertMsg (platforms == expected.platforms)
      "iii-packages: ${system} iii.meta.platforms must be exactly [ ${lib.concatStringsSep " " expected.platforms} ], got [ ${lib.concatStringsSep " " platforms} ].";
    assert lib.assertMsg (urls == [ source.url ])
      "iii-packages: ${system} iii.src.urls must be exactly [ ${source.url} ], got [ ${lib.concatStringsSep " " urls} ].";
    assert lib.assertMsg (
      hash == source.hash
    ) "iii-packages: ${system} iii.src.outputHash must be \"${source.hash}\", got \"${hash}\".";
    assert lib.assertMsg (builtins.length workerNames == expected.workerCount)
      "iii-packages: ${system} pkgs.iii-workers must contain exactly ${toString expected.workerCount} worker packages, got ${toString (builtins.length workerNames)} (missing from the package set: [ ${lib.concatStringsSep " " missingWorkers} ]; not in the pinned manifest: [ ${lib.concatStringsSep " " unexpectedWorkers} ]).";
    assert lib.assertMsg (missingWorkers == [ ] && unexpectedWorkers == [ ])
      "iii-packages: ${system} pkgs.iii-workers attribute names must equal the pinned manifest keys; missing from the package set: [ ${lib.concatStringsSep " " missingWorkers} ]; not in the pinned manifest: [ ${lib.concatStringsSep " " unexpectedWorkers} ].";
    assert lib.assertMsg (presentExcluded == [ ])
      "iii-packages: ${system} pkgs.iii-workers must exclude the non-catalog registry entries [ ${lib.concatStringsSep " " excludedNames} ]; present: [ ${lib.concatStringsSep " " presentExcluded} ].";
    lib.concatStringsSep "\n" (
      [
        "${system}: iii ${version} (${sourceRevision}); platforms=[ ${lib.concatStringsSep " " platforms} ]; src=${source.url}; hash=${hash}"
      ]
      ++ map (checkWorker system systemPkgs) manifestNames
    );
in
pkgs.runCommand "iii-packages"
  {
    iiiPackageReport = lib.concatStringsSep "\n" (map checkSystem systems);
  }
  ''
    printf '%s\n' "$iiiPackageReport" > "$out"
  ''
