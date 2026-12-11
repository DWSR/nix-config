# The default masterKeyReference names an entry absent from keychainSecrets.
{ ... }:
{
  home.mcp.keychainSecrets."other-secret" = "fixture-placeholder";
  programs.litellm.enable = true;
  programs.litellm.settings.model_list = [
    {
      model_name = "fixture-model";
      litellm_params.model = "openai/fixture-model";
    }
  ];
}
