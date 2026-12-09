# Declarative contract for the MCP package overlay: the declared package
# surface, its pname/version/mainProgram table, foreign-dependency exclusion,
# and the package platform gates. Mirrors the `expected` table and problem
# collection in flakes/mcp/checks/default.nix.
{
  pkgs,
  system,
  ...
}:
let
  inherit (pkgs) lib;

  mcpOverlay = import ../../pkgs/mcp-servers.nix;
  surface = mcpOverlay pkgs pkgs;

  expected = lib.mapAttrs (name: value: value // { pname = name; }) {
    ast-grep-mcp = {
      version = "0.1.0";
      mainProgram = "ast-grep-mcp";
    };
    chrome-devtools-mcp = {
      version = "1.7.0";
      mainProgram = "chrome-devtools-mcp";
    };
    buildkite-mcp-server = {
      version = "1.0.0";
      mainProgram = "buildkite-mcp-server";
    };
    gh-stack-mcp = {
      version = "0.1.0";
      mainProgram = "gh-stack-mcp";
    };
    github-mcp-server = {
      version = "1.11.0";
      mainProgram = "github-mcp-server";
    };
    slack-mcp-server = {
      version = "1.2.3";
      mainProgram = null;
    };
    grep-app-mcp = {
      version = "1.0.0";
      mainProgram = "grep-app-mcp";
    };
    git-mcp-server = {
      version = "2.15.1";
      mainProgram = "git-mcp-server";
    };
    fastmail-mcp = {
      version = "1.8.2";
      mainProgram = "fastmail-mcp";
    };
    mcp-server-time = {
      version = "2026.1.26";
      mainProgram = "mcp-server-time";
    };
    mcpproxy-go = {
      version = "0.67.0";
      mainProgram = "mcpproxy";
    };
    mcpproxy-purge-tool-calls = {
      version = "1";
      mainProgram = "mcpproxy-purge-tool-calls";
    };
    gcloud-mcp = {
      version = "0.5.3";
      mainProgram = "gcloud-mcp";
    };
    observability-mcp = {
      version = "0.2.3";
      mainProgram = "observability-mcp";
    };
    storage-mcp = {
      version = "0.3.3";
      mainProgram = "storage-mcp";
    };
  };

  names = builtins.attrNames expected;

  # nixpkgs-unstable dropped x86_64-darwin; gh-stack is the one moved package
  # that resolves through it, so its assertions stay on the supported systems.
  hasGhStack = system != "x86_64-darwin";

  versionMismatches =
    name:
    lib.optional (!(surface ? ${name}) || (surface.${name}.version or null) != expected.${name}.version)
      "${name}: expected version ${expected.${name}.version}, got ${
        surface.${name}.version or "missing"
      }";
  pnameMismatches =
    name:
    lib.optional (
      !(surface ? ${name}) || (surface.${name}.pname or null) != expected.${name}.pname
    ) "${name}: expected pname ${expected.${name}.pname}";
  mainProgramMismatches =
    name:
    lib.optional
      (!(surface ? ${name}) || (surface.${name}.meta.mainProgram or null) != expected.${name}.mainProgram)
      "${name}: expected mainProgram ${toString expected.${name}.mainProgram}, got ${
        toString (surface.${name}.meta.mainProgram or null)
      }";
  problemNames = if hasGhStack then names else builtins.filter (name: name != "gh-stack-mcp") names;
  problems =
    lib.optional (builtins.attrNames surface != names)
      "surface mismatch: expected ${lib.concatStringsSep ", " names}; got ${lib.concatStringsSep ", " (builtins.attrNames surface)}"
    ++ lib.optional (
      surface ? obsidian-importer-deps
    ) "foreign dependency obsidian-importer-deps must stay out of the MCP overlay"
    ++ lib.optional (
      surface ? opencode-cost-diagnosis-deps
    ) "foreign dependency opencode-cost-diagnosis-deps must stay out of the MCP overlay"
    ++ lib.concatMap versionMismatches problemNames
    ++ lib.concatMap pnameMismatches problemNames
    ++ lib.concatMap mainProgramMismatches problemNames
    ++ lib.optional (
      hasGhStack && surface.gh-stack-mcp.meta.platforms != lib.platforms.darwin
    ) "gh-stack-mcp: expected the Darwin platform gate"
    ++ lib.optional (
      surface.git-mcp-server.meta.platforms != lib.platforms.unix
    ) "git-mcp-server: expected the unix platform gate"
    ++ lib.optional (
      surface.mcp-server-time.meta.platforms != lib.platforms.unix
    ) "mcp-server-time: expected the unix platform gate";

  expectedPackages = builtins.listToAttrs (
    map (name: {
      inherit name;
      value = {
        inherit (expected.${name}) version pname mainProgram;
      };
    }) problemNames
  );

  actualPackages = builtins.listToAttrs (
    map (name: {
      inherit name;
      value = {
        version = surface.${name}.version or null;
        pname = surface.${name}.pname or null;
        mainProgram = surface.${name}.meta.mainProgram or null;
      };
    }) problemNames
  );

  foreignDependencies = builtins.filter (name: surface ? ${name}) [
    "obsidian-importer-deps"
    "opencode-cost-diagnosis-deps"
  ];

  expectedPlatformGates = {
    ghStackDarwin = if hasGhStack then true else null;
    gitMcpServerUnix = true;
    mcpServerTimeUnix = true;
  };

  actualPlatformGates = {
    ghStackDarwin =
      if hasGhStack then surface.gh-stack-mcp.meta.platforms == lib.platforms.darwin else null;
    gitMcpServerUnix = surface.git-mcp-server.meta.platforms == lib.platforms.unix;
    mcpServerTimeUnix = surface.mcp-server-time.meta.platforms == lib.platforms.unix;
  };
in
{
  suites."mcp/packages".tests = [
    {
      name = "mcp-packages";
      type = "unit";
      expected = {
        problems = [ ];
        surfaceNames = names;
        inherit hasGhStack;
        packages = expectedPackages;
        foreignDependencies = [ ];
        platformGates = expectedPlatformGates;
      };
      actual = {
        inherit problems hasGhStack foreignDependencies;
        surfaceNames = builtins.attrNames surface;
        packages = actualPackages;
        platformGates = actualPlatformGates;
      };
    }
  ];
}
