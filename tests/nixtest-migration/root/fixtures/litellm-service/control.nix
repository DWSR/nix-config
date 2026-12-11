# Valid Home Manager control for the root LiteLLM service evaluator boundary.
{ ... }:
{
  home.mcp.keychainSecrets."litellm-master-key" = "fixture-placeholder";
  programs.litellm.enable = true;
  programs.litellm.settings.model_list = [
    {
      model_name = "fixture-model";
      model_info.mode = "chat";
      litellm_params.model = "openai/fixture-model";
    }
  ];
}
