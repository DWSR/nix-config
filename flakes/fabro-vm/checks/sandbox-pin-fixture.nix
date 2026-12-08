# Pin fixture: the pure lock-edge resolution, the recursive prewarm walk over
# a synthetic input graph, and the manifest derivation, all without the VM
# host, root lock, or network access. The negative lock fixtures prove the
# named failure paths instead of only the happy path.
{ pkgs, ... }:
let
  inherit (pkgs) lib;

  pinsFor = lockFile: import ../lib/sandbox-pins.nix { inherit lockFile; };
  fixtureLock = name: ../tests/sandbox/fixtures/${name};

  pinnedRev = "8e875fb8eeb28947e2b4c3e7552f511d8d1f405a";
  pinnedNarHash = "sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A=";

  pinnedCheck =
    lockFile:
    import ../scripts/fabro-sandbox-pinned.nix {
      inherit pkgs lockFile;
    };

  wrapper = {
    renamed = pinnedCheck (fixtureLock "flake.lock.renamed");
    follows = pinnedCheck (fixtureLock "flake.lock.follows");
  };

  wrapperFailure = lockFile: builtins.tryEval (pinnedCheck lockFile);

  wrapperFailures = {
    unpinned = wrapperFailure (fixtureLock "flake.lock.unpinned");
    missing = wrapperFailure (fixtureLock "flake.lock.missing");
    dangling = wrapperFailure (fixtureLock "flake.lock.dangling");
  };

  graph = {
    self = {
      outPath = "/fixture/root";
      inputs = { };
    };
    nixpkgs = {
      outPath = "/fixture/nixpkgs";
      inputs = { };
    };
    nixtest = {
      outPath = "/fixture/nixtest";
      inputs = {
        nixtest-src = {
          outPath = "/fixture/nixtest-src";
          inputs = { };
        };
      };
    };
    nixtest-other = {
      outPath = "/fixture/nixtest-other";
      inputs = { };
    };
    fenix = {
      outPath = "/fixture/fenix";
      inputs = {
        nixpkgs = {
          outPath = "/fixture/nixpkgs";
          inputs = { };
        };
        rust-analyzer-src = {
          outPath = "/fixture/rust-analyzer-src";
          inputs = { };
        };
      };
    };
    nix-snapshotter = {
      outPath = "/fixture/nix-snapshotter";
      inputs = {
        globset = {
          outPath = "/fixture/globset";
          inputs = { };
        };
      };
    };
    root-other = {
      outPath = "/fixture/root-other";
      inputs = { };
    };
    area-fly = {
      outPath = "/fixture/root/flakes/fly";
      inputs = {
        nixpkgs = {
          outPath = "/fixture/nixpkgs";
          inputs = { };
        };
        fly-src = {
          outPath = "/fixture/fly-src";
          inputs = { };
        };
        nixtest = {
          outPath = "/fixture/nixtest";
          inputs = {
            followed = {
              outPath = "/fixture/nixtest-followed-src";
              inputs = { };
            };
          };
        };
      };
    };
    area-checkout = {
      outPath = "/fixture/root";
      inputs = {
        homebrew = {
          outPath = "/fixture/homebrew";
          inputs = { };
        };
      };
    };
  };

  walk = import ../scripts/fabro-flake-inputs.nix {
    inputs = builtins.removeAttrs graph [ "self" ];
    rootOutPath = graph.self.outPath;
  };

  manifestSources = [
    "/fixture/nixpkgs"
    "/fixture/rust-analyzer-src"
  ];
  manifest = import ../scripts/fabro-sandbox-prewarm.nix {
    inherit lib pkgs;
    sources = manifestSources;
  };

  report = {
    pins = {
      real = pinsFor (fixtureLock "flake.lock.renamed");
      renamed = pinsFor (fixtureLock "flake.lock.renamed");
      follows = pinsFor (fixtureLock "flake.lock.follows");
      unpinned = pinsFor (fixtureLock "flake.lock.unpinned");
      missing = pinsFor (fixtureLock "flake.lock.missing");
      dangling = pinsFor (fixtureLock "flake.lock.dangling");
    };
    wrapper = {
      renamed = {
        inherit (wrapper.renamed) name;
        inherit (wrapper.renamed) rev narHash;
        inherit (wrapper.renamed.passthru) node;
      };
      follows = {
        inherit (wrapper.follows) name;
        inherit (wrapper.follows) rev narHash;
        inherit (wrapper.follows.passthru) node;
      };
    };
    prewarm = {
      inherit walk;
      manifest = {
        inherit (manifest) name buildCommand;
        sources = manifest.passthru.sources;
      };
    };
    root = null;
  };
in
assert lib.assertMsg (
  report.pins.real.error == null
) "sandbox-pin-fixture: the optional-node fixture lock must resolve a pinned nix-snapshotter edge.";
assert lib.assertMsg (
  report.pins.renamed.nodeName == "nix-snapshotter_2"
) "sandbox-pin-fixture: the pin must resolve from the root edge, not the literal node label.";
assert lib.assertMsg (
  report.pins.follows.error == null
) "sandbox-pin-fixture: a follows-path root edge must resolve to its pinned node.";
assert lib.assertMsg (
  report.pins.unpinned.error != null
) "sandbox-pin-fixture: an unpinned node must report a named error.";
assert lib.assertMsg (
  report.pins.missing.error != null
) "sandbox-pin-fixture: a missing root edge must report a named error.";
assert lib.assertMsg (
  report.pins.dangling.error != null
) "sandbox-pin-fixture: a dangling root edge must report a named error.";
assert lib.assertMsg (
  wrapper.renamed.name == "fabro-sandbox-pinned"
) "sandbox-pin-fixture: the pinned wrapper must build the fabro-sandbox-pinned derivation.";
assert lib.assertMsg (
  wrapper.renamed.passthru.node == "nix-snapshotter_2"
) "sandbox-pin-fixture: the pinned wrapper must report the root-edge node.";
assert lib.assertMsg (
  wrapper.renamed.rev == pinnedRev
) "sandbox-pin-fixture: the pinned wrapper must report the locked revision.";
assert lib.assertMsg (
  wrapper.renamed.narHash == pinnedNarHash
) "sandbox-pin-fixture: the pinned wrapper must report the locked narHash.";
assert lib.assertMsg (
  wrapper.follows.passthru.node == "nix-snapshotter_2"
) "sandbox-pin-fixture: the pinned wrapper must resolve a follows root edge.";
assert lib.assertMsg (
  !wrapperFailures.unpinned.success
) "sandbox-pin-fixture: the pinned wrapper must reject an unpinned node.";
assert lib.assertMsg (
  !wrapperFailures.missing.success
) "sandbox-pin-fixture: the pinned wrapper must reject a missing root edge.";
assert lib.assertMsg (
  !wrapperFailures.dangling.success
) "sandbox-pin-fixture: the pinned wrapper must reject a dangling root edge.";
pkgs.runCommand "sandbox-pin-fixture"
  {
    nativeBuildInputs = [
      pkgs.nodejs
      pkgs.nix
    ];
    SANDBOX_REPORT = pkgs.writeText "sandbox-pin-fixture.json" (builtins.toJSON report);
    SANDBOX_AREA_ROOT = ../.;
  }
  ''
    cp -R ${../tests/sandbox} tests
    chmod -R u+w tests
    node --test tests/pin.test.js
    touch $out
  ''
