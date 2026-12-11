# Enabled LiteLLM module with no settings; the settings assertion must fire.
{ ... }:
{
  home.mcp.keychainSecrets."litellm-master-key" = "fixture-placeholder";
  programs.litellm.enable = true;
}
