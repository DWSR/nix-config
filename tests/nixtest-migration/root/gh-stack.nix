# Root-owned GH Stack registration Nixtest cases (spec nixtest-root-contracts,
# task 2.14; Requirements 1.1-1.4, 2.1, 2.4, 3.1-3.3, 4.1, 4.2, 4.4,
# 5.1-5.4).
#
# The subject is the actual personal Darwin Home Manager configuration. The
# cases read the declared `home.mcp.extraServers` entry, the installed gh-stack
# extension metadata, the rendered mcpproxy configuration, the preserved
# GitHub upstream, and the OpenCode wrapper, plus the actual composition source
# for the legacy `gh-stack-mcp` check. They never activate the host, execute a
# package binary, start mcpproxy, run a proxy/search request, read the package
# wrapper contents, contact GitHub, or read a secret value. Proxy routing,
# timeout, loopback, package wrapper, and runbook behavior stay in the legacy
# `gh-stack-mcp` runtime suite.
{
  lib,
  personal,
  src,
  ...
}:
let
  inherit (lib) filter;

  discard = value: builtins.unsafeDiscardStringContext value;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  splitStrings = pattern: text: builtins.filter builtins.isString (builtins.split pattern text);

  suffixAfterFirst =
    pattern: text:
    let
      parts = splitStrings pattern text;
    in
    if builtins.length parts < 2 then "" else builtins.elemAt parts 1;

  beforeFirst =
    pattern: text:
    let
      parts = splitStrings pattern text;
    in
    if builtins.length parts < 2 then "" else builtins.head parts;

  host = personal;
  renderedText = discard host.xdg.configFile."mcpproxy/mcp_config.json".text;
  rendered = builtins.fromJSON renderedText;
  servers = rendered.mcpServers or [ ];

  ghStackServers = filter (server: (server.name or null) == "gh-stack-mcp") servers;
  ghStackServer = if ghStackServers == [ ] then { } else builtins.head ghStackServers;
  githubServers = filter (server: (server.name or null) == "github") servers;
  githubServer = if githubServers == [ ] then { } else builtins.head githubServers;

  source = host.home.mcp.extraServers.gh-stack-mcp or { };
  sourceExists = host.home.mcp.extraServers ? gh-stack-mcp;
  sourceCount = builtins.length (
    filter (name: name == "gh-stack-mcp") (builtins.attrNames host.home.mcp.extraServers)
  );
  sourceAttributes = builtins.attrNames source;
  sourceCommand = discard (source.command or "");
  sourcePackagePath = if source ? command then builtins.dirOf (builtins.dirOf sourceCommand) else "";

  extensionPackages = filter (
    extension: (extension.pname or "") == "gh-stack"
  ) host.programs.gh.extensions;
  extensions = map (extension: {
    pname = extension.pname or null;
    version = extension.version or null;
    storePath = discard (toString extension);
  }) extensionPackages;
  extension =
    if extensions == [ ] then
      {
        pname = null;
        version = null;
        storePath = "";
      }
    else
      builtins.head extensions;

  hostPackageNames = map (package: package.name or "") host.home.packages;
  installedGhStackPackages = filter (
    name: builtins.match ".*gh-stack-mcp.*" name != null
  ) hostPackageNames;
  ghStackRelatedSecretNames = filter (name: builtins.match ".*gh[-_]stack.*" name != null) (
    builtins.attrNames host.home.mcp.keychainSecrets
  );
  ghStackRelatedFileEnvNames = filter (name: builtins.match ".*gh[-_]stack.*" name != null) (
    builtins.attrNames host.home.mcp.fileSourcedEnv
  );

  ghStack = {
    name = ghStackServer.name or null;
    protocol = ghStackServer.protocol or null;
    command = discard (ghStackServer.command or "");
    args = ghStackServer.args or [ ];
    enabled = ghStackServer.enabled or false;
    quarantined = ghStackServer.quarantined or true;
    hasEnv = ghStackServer ? env;
    hasHeaders = ghStackServer ? headers;
    hasUrl = ghStackServer ? url;
    hasOauth = ghStackServer ? oauth;
    hasDiscoveryOverride = ghStackServer ? tool_discovery_interval;
  };

  github = {
    name = githubServer.name or null;
    protocol = githubServer.protocol or null;
    command = discard (githubServer.command or "");
    args = githubServer.args or [ ];
    enabled = githubServer.enabled or false;
    hasGithubTokenEnv = (githubServer ? env) && (githubServer.env ? GITHUB_PERSONAL_ACCESS_TOKEN);
  };

  opencodeMcp = host.programs.opencode.settings.mcp or { };
  opencodeMcpNames = builtins.attrNames opencodeMcp;
  opencodeMcpproxy = opencodeMcp.mcpproxy or { };

  composition = builtins.readFile (src + "/flake/outputs.nix");
  compositionBlock = beforeFirst "\n    in\n" (suffixAfterFirst "ghStackMcpChecks =" composition);
in
{
  suites."root/gh-stack".tests = [
    {
      name = "personal host renders one packaged gh-stack-mcp stdio upstream through mcpproxy";
      type = "assertions";
      assertions = {
        "the personal host declares gh-stack-mcp once in home.mcp.extraServers" =
          sourceExists && sourceCount == 1 && sourceAttributes == [ "command" ];

        "the declaration uses the packaged 0.1.0 stdio executable with no extra fields" =
          builtins.match ".*/[^/]*gh-stack-mcp-0\\.1\\.0" sourcePackagePath != null
          && sourceCommand == "${sourcePackagePath}/bin/gh-stack-mcp"
          && !(source ? type)
          && !(source ? args)
          && !(source ? env)
          && !(source ? headers)
          && !(source ? url)
          && !(source ? oauth)
          && !(source ? tool_discovery_interval);

        "the host installs exactly one gh-stack extension at v0.1.1" =
          builtins.length extensions == 1 && extension.pname == "gh-stack" && extension.version == "0.1.1";

        "the declaration adds no package or secret input" =
          installedGhStackPackages == [ ]
          && ghStackRelatedSecretNames == [ ]
          && ghStackRelatedFileEnvNames == [ ];

        "mcpproxy keeps its listener, routing, shared deadline, and disabled discovery sweep" =
          rendered.listen == "127.0.0.1:8080"
          && rendered.routing_mode == "retrieve_tools"
          && rendered.call_tool_timeout == "15m15s"
          && rendered.tool_discovery_interval == "0s";

        "mcpproxy renders exactly one packaged gh-stack-mcp stdio upstream" =
          builtins.length ghStackServers == 1
          &&
            ghStack == {
              name = "gh-stack-mcp";
              protocol = "stdio";
              command = sourceCommand;
              args = [ ];
              enabled = true;
              quarantined = false;
              hasEnv = false;
              hasHeaders = false;
              hasUrl = false;
              hasOauth = false;
              hasDiscoveryOverride = false;
            };

        "mcpproxy preserves the existing GitHub MCP upstream" =
          builtins.length githubServers == 1
          && github.name == "github"
          && github.protocol == "stdio"
          && builtins.match ".*/bin/github-mcp-server" github.command != null
          &&
            github.args == [
              "stdio"
              "--toolsets=all"
            ]
          && github.enabled
          && github.hasGithubTokenEnv;

        "OpenCode keeps mcpproxy as the sole MCP entry with the loopback endpoint and timeout" =
          opencodeMcpNames == [ "mcpproxy" ]
          &&
            opencodeMcpproxy == {
              enabled = true;
              timeout = 930000;
              type = "remote";
              url = "http://127.0.0.1:8080/mcp";
            };
      };
    }
    {
      name = "root gh-stack-mcp check keeps the original area wiring";
      type = "assertions";
      assertions = {
        "the composition declares ghStackMcpChecks before the composed check set" = compositionBlock != "";

        "the legacy gh-stack-mcp check stays aarch64-darwin only" =
          search "system == \"aarch64-darwin\"" compositionBlock;

        "the legacy check keeps the Go modules and Go 1.26 toolchain inputs" =
          search "pkgs\\.gh-stack-mcp\\.goModules" compositionBlock
          && search "pkgs\\.go_1_26" compositionBlock;

        "the legacy check keeps the vendored Go package tests" =
          search "go test -mod=vendor \\./\\.\\.\\." compositionBlock;

        "the legacy check keeps the packaged gh-stack-mcp input" =
          search "pkgs\\.gh-stack-mcp([^[:alnum:]_.-]|$)" compositionBlock;

        "the legacy check keeps the proxy-contract runtime suite" =
          search "flakes/mcp/tests/gh-stack-mcp/proxy-contract\\.test\\.js" compositionBlock;
      };
    }
  ];
}
