# Root-owned grep.app registration Nixtest cases (spec nixtest-root-contracts,
# task 2.14; Requirements 1.1-1.4, 2.1, 2.4, 3.1-3.3, 4.1, 4.2, 4.4,
# 5.1-5.4).
#
# The subject is the actual personal Darwin Home Manager configuration. The
# cases read the rendered mcpproxy server list and the OpenCode wrapper entry.
# They never activate the host, build or execute the grep-app package binary,
# start mcpproxy, run a search request, contact grep.app, or read a secret
# value. Package metadata and built executable output stay in the legacy
# `grep-app-mcp` runtime suite.
{
  lib,
  personal,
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
  grepApp = serverByName.grep-app or { };
  grepAppCommand = discard (grepApp.command or "");

  preservedServerNames = [
    "github"
    "time"
    "instances-mcp"
    "git-mcp"
    "agentmemory"
    "grep-app"
    "fastmail"
    "kagi"
    "slack-hangops"
    "beeper"
  ];
  missingServerNames = filter (name: !(builtins.elem name serverNames)) preservedServerNames;

  opencodeMcp = host.programs.opencode.settings.mcp or { };
  opencodeMcpNames = builtins.attrNames opencodeMcp;
  opencodeMcpproxy = opencodeMcp.mcpproxy or { };
in
{
  suites."root/grep-app".tests = [
    {
      name = "personal host renders grep-app upstream through mcpproxy and preserves existing servers";
      type = "assertions";
      assertions = {
        "the rendered server list keeps the existing servers without Obsidian" =
          missingServerNames == [ ] && !(builtins.elem "obsidian" serverNames);

        "mcpproxy keeps retrieve_tools routing" = rendered.routing_mode == "retrieve_tools";

        "grep-app renders as one enabled, unquarantined stdio upstream" =
          grepApp.name == "grep-app"
          && grepApp.protocol == "stdio"
          && grepApp.enabled
          && !(grepApp.quarantined or true)
          && (grepApp.args or [ ]) == [ ];

        "the grep-app command points at the packaged executable" =
          builtins.match ".*/[^/]*grep-app-mcp-[^/]+/bin/grep-app-mcp" grepAppCommand != null;
      };
    }
    {
      name = "opencode MCP config keeps only the mcpproxy wrapper entry";
      type = "assertions";
      assertions = {
        "no direct grep-app OpenCode MCP entry exists" = opencodeMcpNames == [ "mcpproxy" ];

        "the mcpproxy wrapper keeps the loopback endpoint and timeout" =
          opencodeMcpproxy == {
            enabled = true;
            type = "remote";
            url = "http://127.0.0.1:8080/mcp";
            timeout = 930000;
          };
      };
    }
  ];
}
