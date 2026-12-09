{
  pkgs,
  ...
}:
let
  inherit (pkgs) lib;

  # The pure lock-edge fixtures, the synthetic input graph, the prewarm walk,
  # and the manifest derivation from checks/sandbox-pin-fixture.nix. The area
  # fixture never imports the root lock or the real guest; the root
  # `fabro-sandbox-tests` check keeps the real prewarm subject.
  pinnedRev = "8e875fb8eeb28947e2b4c3e7552f511d8d1f405a";
  pinnedNarHash = "sha256-uPdgkgNV4nOKeGRH2Ucy0XlR0pVgfxvi7w55GfBVo3A=";

  fixtureLock = name: ../../tests/sandbox/fixtures/${name};

  pinsFor = lockFile: import ../../lib/sandbox-pins.nix { inherit lockFile; };

  pinnedCheck =
    lockFile:
    import ../../scripts/fabro-sandbox-pinned.nix {
      inherit pkgs lockFile;
    };

  locks = {
    renamed = fixtureLock "flake.lock.renamed";
    follows = fixtureLock "flake.lock.follows";
    unpinned = fixtureLock "flake.lock.unpinned";
    missing = fixtureLock "flake.lock.missing";
    dangling = fixtureLock "flake.lock.dangling";
  };

  pins = {
    # The synthetic fixture has no root lock, so the renamed fixture lock is
    # the local stand-in for the root-edge resolution.
    real = pinsFor locks.renamed;
    renamed = pinsFor locks.renamed;
    follows = pinsFor locks.follows;
    unpinned = pinsFor locks.unpinned;
    missing = pinsFor locks.missing;
    dangling = pinsFor locks.dangling;
  };

  wrapper = {
    renamed = pinnedCheck locks.renamed;
    follows = pinnedCheck locks.follows;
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

  walk = import ../../scripts/fabro-flake-inputs.nix {
    inputs = builtins.removeAttrs graph [ "self" ];
    rootOutPath = graph.self.outPath;
  };

  manifestSources = [
    "/fixture/nixpkgs"
    "/fixture/rust-analyzer-src"
  ];

  manifest = import ../../scripts/fabro-sandbox-prewarm.nix {
    inherit lib pkgs;
    sources = manifestSources;
  };

  contains = fragment: text: builtins.isString text && lib.hasInfix fragment text;

  includes = values: expected: lib.all (value: lib.elem value values) expected;

  containsAll = fragments: text: lib.all (fragment: contains fragment text) fragments;

  excludes = values: excluded: lib.all (value: !(lib.elem value values)) excluded;
in
{
  suites."fabro-vm/sandbox-pin".tests = [
    {
      name = "the pinned-input check resolves the nix-snapshotter node from its root edge";
      type = "assertions";
      assertions = {
        "the root edge resolves without an error" = pins.real.error == null;
        "the root edge resolves to a lock node" = pins.real.nodeName != null;
        "the synthetic fixture resolves the suffixed node label" =
          pins.real.nodeName == "nix-snapshotter_2";
        "the locked revision matches the fixture" = pins.real.rev == pinnedRev;
        "the locked narHash matches the fixture" = pins.real.narHash == pinnedNarHash;
        "the locked revision is a 40-character hex id" =
          builtins.match "[0-9a-f]{40}" pins.real.rev != null;
        "the locked narHash is a sha256 hash" = lib.hasPrefix "sha256-" pins.real.narHash;
      };
    }
    {
      name = "a renamed node label still resolves through the root edge";
      type = "assertions";
      assertions = {
        "the renamed fixture resolves the suffixed node label" =
          pins.renamed.nodeName == "nix-snapshotter_2";
        "the renamed fixture keeps the locked revision" = pins.renamed.rev == pinnedRev;
        "the renamed fixture keeps the locked narHash" = pins.renamed.narHash == pinnedNarHash;
      };
    }
    {
      name = "the root edge can be a follows path";
      type = "assertions";
      assertions = {
        "the follows edge resolves without an error" = pins.follows.error == null;
        "the follows edge resolves the suffixed node label" = pins.follows.nodeName == "nix-snapshotter_2";
        "the follows edge keeps the locked revision" = pins.follows.rev == pinnedRev;
        "the follows edge keeps the locked narHash" = pins.follows.narHash == pinnedNarHash;
      };
    }
    {
      name = "an unpinned node resolved through the root edge fails with a named message";
      type = "assertions";
      assertions = {
        "the unpinned fixture reports an error" = pins.unpinned.error != null;
        "the error names the node and root edge" =
          contains "fabro-sandbox-pinned: the node 'nix-snapshotter_2' resolved from flake.lock root.inputs.nix-snapshotter is unpinned" pins.unpinned.error;
      };
    }
    {
      name = "a pinned node without a root edge fails with a named message";
      type = "assertions";
      assertions = {
        "the missing-edge fixture reports an error" = pins.missing.error != null;
        "the error names the missing root edge" =
          contains "fabro-sandbox-pinned: flake.lock has no root.inputs.nix-snapshotter edge" pins.missing.error;
      };
    }
    {
      name = "a dangling root edge fails with a named message";
      type = "assertions";
      assertions = {
        "the dangling-edge fixture reports an error" = pins.dangling.error != null;
        "the error names the dangling root edge" =
          contains "fabro-sandbox-pinned: flake.lock root.inputs.nix-snapshotter edge is dangling" pins.dangling.error;
      };
    }
    {
      name = "the pinned wrapper reports the resolved node and locked identity";
      type = "assertions";
      assertions = {
        "the renamed wrapper is the fabro-sandbox-pinned derivation" =
          wrapper.renamed.name == "fabro-sandbox-pinned";
        "the renamed wrapper reports the root-edge node" =
          wrapper.renamed.passthru.node == "nix-snapshotter_2";
        "the renamed wrapper reports the locked revision" = wrapper.renamed.rev == pinnedRev;
        "the renamed wrapper reports the locked narHash" = wrapper.renamed.narHash == pinnedNarHash;
        "the follows wrapper is the fabro-sandbox-pinned derivation" =
          wrapper.follows.name == "fabro-sandbox-pinned";
        "the follows wrapper reports the root-edge node" =
          wrapper.follows.passthru.node == "nix-snapshotter_2";
        "the follows wrapper reports the locked revision" = wrapper.follows.rev == pinnedRev;
        "the follows wrapper reports the locked narHash" = wrapper.follows.narHash == pinnedNarHash;
      };
    }
    {
      name = "the pinned wrapper evaluates to the pinned derivation from a renamed node";
      type = "assertions";
      assertions = {
        "the renamed wrapper evaluates" = wrapper.renamed.name == "fabro-sandbox-pinned";
        "the evaluated wrapper reports the root-edge node" =
          wrapper.renamed.passthru.node == "nix-snapshotter_2";
        "the evaluated wrapper reports the locked revision" = wrapper.renamed.rev == pinnedRev;
        "the evaluated wrapper reports the locked narHash" = wrapper.renamed.narHash == pinnedNarHash;
      };
    }
    {
      name = "the pinned wrapper accepts a follows root edge";
      type = "assertions";
      assertions = {
        "the follows wrapper evaluates" = wrapper.follows.name == "fabro-sandbox-pinned";
        "the evaluated wrapper reports the root-edge node" =
          wrapper.follows.passthru.node == "nix-snapshotter_2";
        "the evaluated wrapper reports the locked revision" = wrapper.follows.rev == pinnedRev;
        "the evaluated wrapper reports the locked narHash" = wrapper.follows.narHash == pinnedNarHash;
      };
    }
    {
      name = "the walk covers transitive inputs that skip the root nixpkgs";
      type = "assertions";
      assertions."the walk includes every transitive external source" = includes walk [
        "/fixture/nixpkgs"
        "/fixture/fenix"
        "/fixture/nix-snapshotter"
        "/fixture/rust-analyzer-src"
        "/fixture/globset"
        "/fixture/fly-src"
        "/fixture/homebrew"
        "/fixture/root-other"
        "/fixture/nixtest-other"
      ];
    }
    {
      name = "the walk skips the exact test-only nixtest input and its child graph at any depth";
      type = "assertions";
      assertions = {
        "the exact nixtest source and its children are not prewarmed" = excludes walk [
          "/fixture/nixtest"
          "/fixture/nixtest-src"
          "/fixture/nixtest-followed-src"
        ];
        "a sibling sharing only the nixtest name prefix is prewarmed" =
          lib.elem "/fixture/nixtest-other" walk;
      };
    }
    {
      name = "the walk traverses local area nodes without collecting the checkout";
      type = "assertions";
      assertions = {
        "the checkout and its local area subtree are not prewarmed" = excludes walk [
          "/fixture/root"
          "/fixture/root/flakes/fly"
        ];
        "external dependencies of a local area are prewarmed" = includes walk [
          "/fixture/fly-src"
          "/fixture/homebrew"
        ];
        "an external path sharing the root prefix is kept" = lib.elem "/fixture/root-other" walk;
      };
    }
    {
      name = "the walk skips the root self and de-duplicates shared sources";
      type = "assertions";
      assertions = {
        "the shared nixpkgs source appears once" =
          builtins.length (builtins.filter (source: source == "/fixture/nixpkgs") walk) == 1;
        "the root self never appears" =
          builtins.length (builtins.filter (source: source == "/fixture/root") walk) == 0;
      };
    }
    {
      name = "the manifest records every source so the output keeps the references";
      type = "assertions";
      assertions = {
        "the manifest is the fabro-sandbox-flake-inputs derivation" =
          manifest.name == "fabro-sandbox-flake-inputs";
        "the manifest passthru records the two fixture sources" =
          manifest.passthru.sources == manifestSources;
        "the build command lists every locked source" = containsAll manifestSources manifest.buildCommand;
        "the build command records the locked source count" =
          contains "2 locked sources rooted in the guest store" manifest.buildCommand;
        "the build command records the apparent size" =
          contains "total apparent bytes:" manifest.buildCommand;
      };
    }
  ];
}
