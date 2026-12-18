# Declarative contract for the MCP package overlay: the declared package
# surface, its pname/mainProgram identity, foreign-dependency exclusion,
# and the package platform gates. Mirrors the `expected` table and problem
# collection in flakes/mcp/checks/default.nix.
{
  pkgs,
  ...
}:
let
  inherit (pkgs) lib;

  mcpOverlay = import ../../pkgs/mcp-servers.nix;
  surface = mcpOverlay pkgs pkgs;

  expected = lib.mapAttrs (name: value: value // { pname = name; }) {
    ast-grep-mcp = {
      mainProgram = "ast-grep-mcp";
    };
    chrome-devtools-mcp = {
      mainProgram = "chrome-devtools-mcp";
    };
    buildkite-mcp-server = {
      mainProgram = "buildkite-mcp-server";
    };
    gh-stack-mcp = {
      mainProgram = "gh-stack-mcp";
    };
    github-mcp-server = {
      mainProgram = "github-mcp-server";
    };
    slack-mcp-server = {
      mainProgram = null;
    };
    grep-app-mcp = {
      mainProgram = "grep-app-mcp";
    };
    git-mcp-server = {
      mainProgram = "git-mcp-server";
    };
    fastmail-mcp = {
      mainProgram = "fastmail-mcp";
    };
    mcp-server-time = {
      mainProgram = "mcp-server-time";
    };
    mcpproxy-go = {
      mainProgram = "mcpproxy";
    };
    mcpproxy-purge-tool-calls = {
      mainProgram = "mcpproxy-purge-tool-calls";
    };
    gcloud-mcp = {
      mainProgram = "gcloud-mcp";
    };
    observability-mcp = {
      mainProgram = "observability-mcp";
    };
    storage-mcp = {
      mainProgram = "storage-mcp";
    };
  };

  names = builtins.attrNames expected;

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
  problemNames = names;
  problems =
    lib.optional (builtins.attrNames surface != names)
      "surface mismatch: expected ${lib.concatStringsSep ", " names}; got ${lib.concatStringsSep ", " (builtins.attrNames surface)}"
    ++ lib.optional (
      surface ? obsidian-importer-deps
    ) "foreign dependency obsidian-importer-deps must stay out of the MCP overlay"
    ++ lib.concatMap pnameMismatches problemNames
    ++ lib.concatMap mainProgramMismatches problemNames
    ++ lib.optional (
      surface.gh-stack-mcp.meta.platforms != lib.platforms.darwin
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
        inherit (expected.${name}) pname mainProgram;
      };
    }) problemNames
  );

  actualPackages = builtins.listToAttrs (
    map (name: {
      inherit name;
      value = {
        pname = surface.${name}.pname or null;
        mainProgram = surface.${name}.meta.mainProgram or null;
      };
    }) problemNames
  );

  foreignDependencies = builtins.filter (name: surface ? ${name}) [
    "obsidian-importer-deps"
  ];

  expectedPlatformGates = {
    ghStackDarwin = true;
    gitMcpServerUnix = true;
    mcpServerTimeUnix = true;
  };

  actualPlatformGates = {
    ghStackDarwin = surface.gh-stack-mcp.meta.platforms == lib.platforms.darwin;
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
        packages = expectedPackages;
        foreignDependencies = [ ];
        platformGates = expectedPlatformGates;
      };
      actual = {
        inherit problems foreignDependencies;
        surfaceNames = builtins.attrNames surface;
        packages = actualPackages;
        platformGates = actualPlatformGates;
      };
    }
  ];
}
