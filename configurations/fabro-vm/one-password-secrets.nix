{
  fabro-session-secret = "op://Private/Fabro/Session Secret";
  fabro-dev-token = "op://Private/Fabro/Dev Token";
  litellm-master-key = "op://Private/LiteLLM/Master Key";
  opencode-api-key = "op://Private/OpenCode/API Key";
  github-token = "op://Private/GitHub/Tokens/Fabro";
  tailscale-oauth-secret = "op://Infrastructure/Fabro Host Tailscale Credentials/Client Secret";
  build-client-key = "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh";
  build-host-key = "op://Infrastructure/Fabro mac-builder Build Credentials/Host Public Key";
  # The same dedicated client key is used for both builders.
  linux-builder-client-key = "op://Infrastructure/Fabro nix remote builder key/private key?ssh-format=openssh";
}
