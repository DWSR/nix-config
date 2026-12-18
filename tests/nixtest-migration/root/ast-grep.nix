# Root-owned ast-grep package and registration Nixtest cases (spec
# nixtest-root-contracts, task 2.15; Requirements 1.1-1.4, 2.1, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subjects are the actual personal Darwin Home Manager configuration, the
# actual root package selection, and the actual `flake/outputs.nix` composition
# source. The cases read the declared `home.mcp.extraServers` entry, the
# rendered mcpproxy server list, the OpenCode wrapper, pure Nix package
# identity/source values, and the declarative `ast-grep-mcp` selector wiring.
# They never activate the host, build or execute a package binary, run
# `--help`, start mcpproxy, or read a secret value. Built executable output and
# the `--help` smoke path stay in the legacy `ast-grep-mcp` runtime suite.
{
  lib,
  personal,
  astGrepPackage,
  ...
}:
let
  inherit (lib) filter;

  discard = value: builtins.unsafeDiscardStringContext value;

  host = personal;
  renderedText = discard host.xdg.configFile."mcpproxy/mcp_config.json".text;
  rendered = builtins.fromJSON renderedText;
  servers = rendered.mcpServers or [ ];
  serverNames = map (server: server.name or null) servers;
  serverByName = builtins.listToAttrs (
    map (server: {
      inherit (server) name;
      value = server;
    }) servers
  );
  astGrep = serverByName.ast-grep or { };
  astGrepCommand = discard (astGrep.command or "");

  preservedServerNames = [
    "github"
    "time"
    "instances-mcp"
    "git-mcp"
    "agentmemory"
    "grep-app"
    "ast-grep"
    "fastmail"
    "kagi"
    "slack-hangops"
    "beeper"
  ];
  missingServerNames = filter (name: !(builtins.elem name serverNames)) preservedServerNames;

  source = host.home.mcp.extraServers.ast-grep or { };
  sourceExists = host.home.mcp.extraServers ? ast-grep;
  sourceAttributes = builtins.attrNames source;
  sourceCommand = discard (source.command or "");

  astGrepRelated = name: builtins.match ".*ast[-_]grep.*" name != null;
  astGrepSecretNames = filter astGrepRelated (builtins.attrNames host.home.mcp.keychainSecrets);
  astGrepFileSourcedEnvNames = filter astGrepRelated (
    builtins.attrNames host.home.mcp.fileSourcedEnv
  );

  package = astGrepPackage;
in
{
  suites."root/ast-grep".tests = [
    {
      name = "personal host renders ast-grep upstream through mcpproxy and preserves existing servers";
      type = "assertions";
      assertions = {
        "the rendered server list keeps the existing servers without Obsidian" =
          missingServerNames == [ ] && !(builtins.elem "obsidian" serverNames);

        "mcpproxy keeps retrieve_tools routing" = rendered.routing_mode == "retrieve_tools";

        "ast-grep renders as one enabled, unquarantined stdio upstream" =
          astGrep.name == "ast-grep"
          && astGrep.protocol == "stdio"
          && astGrep.enabled
          && !(astGrep.quarantined or true)
          && (astGrep.args or [ ]) == [ ]
          && !(astGrep ? env)
          && !(astGrep ? headers)
          && !(astGrep ? url);

        "the ast-grep command points at the packaged executable" =
          lib.hasSuffix "/bin/ast-grep-mcp" astGrepCommand;
      };
    }
    {
      name = "ast-grep host declarations add no required secrets or direct MCP entries";
      type = "assertions";
      assertions = {
        "the personal host declares ast-grep once with only the packaged command" =
          sourceExists && sourceAttributes == [ "command" ] && sourceCommand == astGrepCommand;

        "the declaration adds no ast-grep keychain secret or file-sourced env" =
          astGrepSecretNames == [ ] && astGrepFileSourcedEnvNames == [ ];
      };
    }
    {
      name = "root ast-grep-mcp package exposes the public executable identity";
      type = "unit";
      expected = {
        pname = "ast-grep-mcp";
        license = "mit";
        mainProgram = "ast-grep-mcp";
      };
      actual = {
        inherit (package) pname;
        inherit (package.meta) mainProgram;
        license = package.meta.license.shortName;
      };
    }
  ];
}
