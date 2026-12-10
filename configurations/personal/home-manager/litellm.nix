{
  inputs,
  ...
}:
# The personal host's LiteLLM gateway: one loopback OpenAI-compatible
# endpoint (`http://127.0.0.1:4000`) in front of the two paid subscriptions
# this machine holds — the ChatGPT Plus/Pro Codex backend (`chatgpt/`, OAuth
# device flow) and OpenCode Go (`openai/` against the Go base URL).
#
# Model records and their placement come from the shared catalog
# (`flakes/litellm/catalog.nix`), the single source the fabro-vm gateway
# serves too, so served ids, limits, modes, provider wiring, and the
# ChatGPT-first ordering cannot drift between the two machines. The host adds
# only what is machine-specific:
#
#   * credentials — the master key and `OPENCODE_API_KEY` resolve from the
#     macOS Keychain by the launchd wrapper (`home.mcp.keychainSecrets`
#     entries below, provisioned by the mcp secrets sync); the ChatGPT
#     subscription needs no key, only the one-time `litellm-chatgpt-login`
#     device flow from a terminal.
#   * the served subset — everything client-callable except the
#     gateway-only decisions entry (see below).
#
# Placement is the catalog's: `gpt-6-luna` carries a ChatGPT deployment at
# order 1 and an OpenCode Go sibling at order 2, so the subscription answers
# while it is healthy and Go takes over when it fails or cools down. Every
# other served id has one deployment; the GPT-6.2 Sol/Astra entries are
# subscription-only (OpenCode Go does not include them).
#
# Not served: `gpt-6-luna-decisions`. That entry backs the guest's judge hub,
# which materializes the ChatGPT OAuth token into an `OPENAI_API_KEY` env file
# from a systemd unit; this host runs no judge and has no such unit.
let
  catalog = inputs.area-litellm.lib.catalog;

  # The client-callable ids: the catalog's own projection, minus the
  # gateway-only decisions entry.
  servedIds = catalog.clientLogicalIds;

  modelList = builtins.filter (entry: builtins.elem entry.model_name servedIds) catalog.modelList;

  # OpenCode Go/Zen reject a request that arrives without the client's
  # `x-opencode-session` header, so the gateway forwards the client headers
  # for those groups only: the catalog's group-scoped forwarding list,
  # restricted to the ids served here.
  forwardedIds = builtins.filter (id: builtins.elem id servedIds) catalog.forwardClientHeaders;
in
{
  programs.litellm = {
    enable = true;

    # `os.environ/OPENCODE_API_KEY` in the catalog resolves from the Keychain
    # entry provisioned for the OpenCode subscription; a missing entry warns
    # and only the Go/Zen deployments fail per request.
    providerKeys.OPENCODE_API_KEY = "opencode-api-key";

    settings = {
      model_list = modelList;

      litellm_settings.model_group_settings = {
        forward_client_headers_to_llm_api = forwardedIds;
      };

      # Same placement policy as the guest: `simple-shuffle` places a new
      # conversation in the lowest healthy order tier by weight — the ChatGPT
      # subscription answers `gpt-6-luna` while it is healthy and the OpenCode
      # Go sibling is the order-2 fallback — pins the conversation for six
      # idle hours keyed by logical model and session identity, and re-picks a
      # sibling inside the tier when a deployment fails (`allowed_fails = 0` +
      # `cooldown_time = 60` take it out of placement for a minute). The
      # ChatGPT deployment sends no header of its own, so the client's
      # `x-opencode-session-id` (OpenCode) or `x-litellm-session-id` is the
      # affinity identity; without one, placement is pure order plus weight.
      router_settings = {
        routing_strategy = "simple-shuffle";
        optional_pre_call_checks = [ "session_affinity" ];
        deployment_affinity_ttl_seconds = 21600;
        num_retries = 0;
        enable_weighted_failover = true;
        allowed_fails = 0;
        cooldown_time = 60;
        max_fallbacks = catalog.maxGroupSize - 1;
      };
    };
  };
}
