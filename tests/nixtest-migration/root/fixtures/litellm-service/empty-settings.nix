# Enabled LiteLLM module with no settings; the settings assertion must fire.
_: {
  home.mcp.keychainSecrets."litellm-master-key" = "fixture-placeholder";
  programs.litellm.enable = true;
}
