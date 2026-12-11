# OPENCODE_API_KEY names a keychain entry absent from keychainSecrets.
_: {
  home.mcp.keychainSecrets."litellm-master-key" = "fixture-placeholder";
  programs.litellm.enable = true;
  programs.litellm.settings.model_list = [
    {
      model_name = "fixture-model";
      litellm_params.model = "openai/fixture-model";
    }
  ];
  programs.litellm.providerKeys.OPENCODE_API_KEY = "opencode-api-key";
}
