# Neutral Home Manager fixture for the reusable `home.mcp` module. The
# fixture supplies placeholder secret references only; no Keychain entry,
# SOPS file, live credential, or production host is read.
{
  pkgs,
  home-manager,
  isDarwin ? false,
}:
let
  # `launchd` is declared by Home Manager only on Darwin. The Linux fixture
  # needs the option path to exist so the shared module evaluates without
  # changing the Darwin host contract.
  launchdShim = { lib, ... }: {
    options.launchd.agents = lib.mkOption {
      type = lib.types.attrsOf (lib.types.attrsOf lib.types.anything);
      default = { };
      description = "Fixture stand-in for the Darwin-only launchd.agents option.";
    };
  };

  fixture = {
    home = {
      username = "mcp-fixture";
      homeDirectory = "/home/mcp-fixture";
      stateVersion = "26.05";
      mcp = {
        githubToken = "\${env:MCP_FIXTURE_GITHUB_TOKEN}";
        keychainSecrets = {
          "mcpproxy-api-key" = "fixture-api-key-reference";
          "mcp-github-token" = "fixture-github-token-reference";
        };
        extraServers = {
          grep-app = {
            command = "${pkgs.grep-app-mcp}/bin/grep-app-mcp";
          };
          ast-grep = {
            command = "${pkgs.ast-grep-mcp}/bin/ast-grep-mcp";
          };
        };
      };
    };
  };

  configuration = home-manager.lib.homeManagerConfiguration {
    inherit pkgs;
    modules = pkgs.lib.optional (!isDarwin) launchdShim ++ [
      ../modules/mcp.nix
      fixture
    ];
  };
in
{
  inherit configuration;

  rendered = builtins.fromJSON (
    builtins.unsafeDiscardStringContext
      configuration.config.xdg.configFile."mcpproxy/mcp_config.json".text
  );
}
