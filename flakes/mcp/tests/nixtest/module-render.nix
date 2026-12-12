# Declarative contract for the reusable `home.mcp` module: the neutral
# Home Manager fixture renders the area grep-app/ast-grep servers and keeps
# the base servers. The retired `serverProblems`/`renderProblems` collection
# in the legacy `flakes/mcp/checks/default.nix` is the baseline this case
# replaces.
{
  pkgs,
  homeManager,
  ...
}:
let
  inherit (pkgs) lib;

  render = import ../mcp-render.nix {
    inherit pkgs;
    home-manager = homeManager;
    isDarwin = pkgs.stdenv.hostPlatform.isDarwin;
  };

  servers = builtins.listToAttrs (
    map (server: {
      inherit (server) name;
      value = server;
    }) render.rendered.mcpServers
  );

  baseServerNames = [
    "github"
    "time"
    "instances-mcp"
    "git-mcp"
  ];
  missingBaseServers = builtins.filter (name: !(servers ? ${name})) baseServerNames;

  expectedCommands = {
    grep-app = "grep-app-mcp-([^/]+)/bin/grep-app-mcp";
    ast-grep = "ast-grep-mcp-([^/]+)/bin/ast-grep-mcp";
  };

  serverProblems = lib.concatMap (
    name:
    let
      server = servers.${name} or null;
    in
    lib.optional (server == null) "${name}: rendered server is missing"
    ++ lib.optionals (server != null) (
      lib.optional (server.protocol != "stdio") "${name}: expected stdio protocol"
      ++ lib.optional (!server.enabled) "${name}: expected enabled"
      ++ lib.optional (server.quarantined or true) "${name}: expected not quarantined"
      ++ lib.optional ((server.args or [ ]) != [ ]) "${name}: expected no args"
      ++ lib.optional (
        builtins.match ".*${expectedCommands.${name}}" (server.command or "") == null
      ) "${name}: command does not point at the area package binary"
    )
  ) (builtins.attrNames expectedCommands);

  renderProblems =
    lib.optional (
      missingBaseServers != [ ]
    ) "missing base servers: ${lib.concatStringsSep ", " missingBaseServers}"
    ++ serverProblems;

  serverSummary =
    name:
    let
      server = servers.${name} or null;
    in
    {
      protocol = server.protocol or null;
      enabled = server.enabled or false;
      quarantined = server.quarantined or true;
      args = server.args or [ ];
      commandMatches = builtins.match ".*${expectedCommands.${name}}" (server.command or "") != null;
    };

  expectedServer = {
    protocol = "stdio";
    enabled = true;
    quarantined = false;
    args = [ ];
    commandMatches = true;
  };

  presentBaseServers = builtins.filter (name: servers ? ${name}) baseServerNames;
in
{
  suites."mcp/module-render".tests = [
    {
      name = "grep-app-mcp-fixture";
      type = "unit";
      expected = {
        problems = [ ];
        baseServers = baseServerNames;
        server = expectedServer;
      };
      actual = {
        problems = renderProblems;
        baseServers = presentBaseServers;
        server = serverSummary "grep-app";
      };
    }
    {
      name = "ast-grep-mcp-fixture";
      type = "unit";
      expected = {
        problems = [ ];
        baseServers = baseServerNames;
        server = expectedServer;
      };
      actual = {
        problems = renderProblems;
        baseServers = presentBaseServers;
        server = serverSummary "ast-grep";
      };
    }
  ];
}
