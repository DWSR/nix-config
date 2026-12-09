{
  lib,
  ...
}:
{
  options.home.mcp = {
    keychainSecrets = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { };
    };
  };
  config = {
    home.mcp.keychainSecrets."some-other-secret" = "x";
    programs.fabro.enable = true;
    programs.fabro.keychainSecrets.SESSION_SECRET = "fabro-session-secret";
  };
}
