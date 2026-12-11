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
  src,
  ...
}:
let
  inherit (lib) filter;

  discard = value: builtins.unsafeDiscardStringContext value;

  afterFirst =
    marker: text:
    let
      parts = lib.splitString marker text;
    in
    if builtins.length parts < 2 then "" else builtins.elemAt parts 1;

  beforeFirst =
    marker: text:
    let
      parts = lib.splitString marker text;
    in
    if builtins.length parts < 2 then "" else builtins.head parts;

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

  opencodeMcp = host.programs.opencode.settings.mcp or { };
  opencodeMcpNames = builtins.attrNames opencodeMcp;
  opencodeMcpproxy = opencodeMcp.mcpproxy or { };

  package = astGrepPackage;
  packagePath = discard "${package}";
  packageDrvPath = discard package.drvPath;
  packageSource = package.src;
  packageSourceDrvPath = discard packageSource.drvPath;
  packageSourceUrl = packageSource.url or "";
  packageSourceRev = packageSource.rev or "";
  packageSourceHash = packageSource.outputHash or "";

  composition = builtins.readFile (src + "/flake/outputs.nix");
  legacyCheckBlock = beforeFirst "\n\n      #" (afterFirst "      ast-grep-mcp =\n" composition);

  overlaySource = builtins.readFile (src + "/overlays/default.nix");
  mcpPackageSource = builtins.readFile (src + "/flakes/mcp/pkgs/mcp-servers.nix");

  rootOverlaySelectsMcpArea =
    lib.hasInfix "mcpServers = inputs.area-mcp.overlays.mcp;" overlaySource
    && lib.hasInfix "(mcpServers final prev)" overlaySource;

  packageSourcePinsAstGrep =
    lib.hasInfix "ast-grep-mcp =" mcpPackageSource
    && lib.hasInfix "pname = \"ast-grep-mcp\";" mcpPackageSource
    && lib.hasInfix "version = \"0.1.0\";" mcpPackageSource
    && lib.hasInfix "rev = \"732c339c3812a44e9111e6c3aefec64894acd58f\";" mcpPackageSource
    && lib.hasInfix "hash = \"sha256-jsKJRr68MsYUy+3siEag+6WAMXHgGug5xkG0Mq3voas=\";" mcpPackageSource;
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
          builtins.match ".*/[^/]*ast-grep-mcp-0\\.1\\.0/bin/ast-grep-mcp" astGrepCommand != null;
      };
    }
    {
      name = "ast-grep host declarations add no required secrets or direct opencode MCP entries";
      type = "assertions";
      assertions = {
        "the personal host declares ast-grep once with only the packaged command" =
          sourceExists
          && sourceAttributes == [ "command" ]
          && builtins.match ".*/[^/]*ast-grep-mcp-0\\.1\\.0/bin/ast-grep-mcp" sourceCommand != null;

        "the declaration adds no ast-grep keychain secret or file-sourced env" =
          astGrepSecretNames == [ ] && astGrepFileSourcedEnvNames == [ ];

        "opencode MCP config keeps only the mcpproxy wrapper entry" = opencodeMcpNames == [ "mcpproxy" ];

        "the mcpproxy wrapper keeps the loopback endpoint and timeout" =
          opencodeMcpproxy == {
            enabled = true;
            type = "remote";
            url = "http://127.0.0.1:8080/mcp";
            timeout = 930000;
          };
      };
    }
    {
      name = "root ast-grep-mcp package keeps its declared identity and pinned source";
      type = "unit";
      expected = {
        pname = "ast-grep-mcp";
        version = "0.1.0";
        name = "ast-grep-mcp-0.1.0";
        packageOutputIsAstGrep = true;
        description = "MCP server for structural code search via ast-grep";
        homepage = "https://github.com/ast-grep/ast-grep-mcp";
        license = "mit";
        mainProgram = "ast-grep-mcp";
        sourceRevision = "732c339c3812a44e9111e6c3aefec64894acd58f";
        sourceUrl = "https://github.com/ast-grep/ast-grep-mcp/archive/732c339c3812a44e9111e6c3aefec64894acd58f.tar.gz";
        sourceHash = "sha256-jsKJRr68MsYUy+3siEag+6WAMXHgGug5xkG0Mq3voas=";
        packageDrvIsAstGrep = true;
        sourceDrvIsFetch = true;
      };
      actual = {
        inherit (package) pname version name;
        packageOutputIsAstGrep = builtins.match ".*/[^/]*ast-grep-mcp-0\\.1\\.0" packagePath != null;
        inherit (package.meta) description homepage mainProgram;
        license = package.meta.license.shortName;
        sourceRevision = packageSourceRev;
        sourceUrl = packageSourceUrl;
        sourceHash = packageSourceHash;
        packageDrvIsAstGrep = builtins.match ".*-ast-grep-mcp-0\\.1\\.0\\.drv" packageDrvPath != null;
        sourceDrvIsFetch = builtins.match ".*-source\\.drv" packageSourceDrvPath != null;
      };
    }
    {
      name = "root ast-grep-mcp check keeps the original runtime suite wiring";
      type = "assertions";
      assertions = {
        "the composition declares the ast-grep-mcp check before the composed check set" =
          legacyCheckBlock != "";

        "the legacy ast-grep-mcp check stays available on every system" =
          !(lib.hasInfix "system ==" legacyCheckBlock);

        "the legacy check keeps the Nix and Node inputs and its runtime suite" =
          lib.hasInfix "pkgs.runCommand \"ast-grep-mcp\"" legacyCheckBlock
          && lib.hasInfix "pkgs.nix" legacyCheckBlock
          && lib.hasInfix "pkgs.nodejs" legacyCheckBlock
          && lib.hasInfix "node --test tests/ast-grep-mcp/" legacyCheckBlock;

        "the selector leaves --help and built artifact checks to the runtime suite" =
          !(lib.hasInfix "--help" legacyCheckBlock);

        "the root overlay delegates the MCP package area" = rootOverlaySelectsMcpArea;

        "the MCP package source declares the pinned ast-grep-mcp derivation" = packageSourcePinsAstGrep;
      };
    }
  ];
}
