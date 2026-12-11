# LiteLLM proxy on the fabro host: one loopback OpenAI-compatible gateway in
# front of the subscription-backed models (the mac's `programs.litellm`
# launchd agent, minus its Keychain machinery). Uses the upstream nixpkgs
# `services.litellm` module (state dir, seeded tiktoken cache, writable-UI
# runtime dir); the fixed `litellm` service account and `DynamicUser = false`
# override live in `./litellm-db.nix`.
#
# The served model list and the header-forwarding list are generated from
# `./catalog.nix`, the single source of the served logical ids: every
# deployment in the catalog becomes one `model_list` entry under a
# provider-free `model_name`, with an explicit deployment id, order, and
# weight. Lower orders are tried first: the OpenAI subscription answers while
# healthy, and OpenCode Go is the ordered fallback.
#
# Forwarding is group-scoped: a logical model is listed when any of its
# deployments' provider requires a client session header, and the same
# forwarding then applies to every sibling, so a unified group forwards the
# same headers to its ChatGPT deployment. LiteLLM strips `Authorization` and
# its special auth headers, then forwards only the documented allowlist —
# `x-*` except `x-stainless-*`, plus `anthropic-beta` (content-type and
# credentials stay behind). The OpenCode Go / Zen upstreams consume the
# forwarded `x-opencode-session` id, which fabro attaches at its provider
# level (`llm.providers.litellm.default_headers` in fabro.nix).
#
# ChatGPT deployments use the ChatGPT subscription (Codex backend; no API
# key — OAuth device flow). The proxy HELD its startup per ChatGPT
# deployment until a human completes the login flow. Provision once on the
# host mac (running `litellm-chatgpt-login` there) and copy the
# ~/.config/litellm credentials JSON into the VM's /var/lib/litellm (state
# dir persists across switches), then restart litellm.service.
# /v1/chat/completions is bridged to the Responses API upstream.
#
# The guest runs the area's pinned LiteLLM (1.113.2, `./litellm-version.nix`
# over the nixpkgs derivation), which also serves
# `/v1/decisions`. The gateway-only `gpt-6-luna-decisions` deployment uses the
# same ChatGPT subscription token, materialized into a root-only environment
# file by `litellm-chatgpt-token.service`; `judge-openai` in the
# software-factory project consumes that route.
#
# Authentication: the proxy enforces a master key, supplied as the
# LITELLM_MASTER_KEY env var from the sops-nix `litellm-env` template
# (decrypted from secrets/fabro-vm.yaml; the same env-var shape the
# mac launchd wrapper used — the config in the store carries no secret).
# Consumers present `Authorization: Bearer <master key>`; in the guest
# that value must also exist in fabro's server vault as LITELLM_API_KEY
# (`fabro secret set`, runs source it there). The template also exports
# OPENCODE_API_KEY for the `os.environ/OPENCODE_API_KEY` references in the
# catalog (the mac's providerKeys equivalent); like the mac, a missing/unset
# key fails the affected deployments per-request, not the proxy itself.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # The served model ids and the header-forwarding list: the catalog is the
  # single source (one deployment per gateway entry).
  inherit (import ./catalog.nix { inherit lib; }) catalog;

  # Same renderer the nixpkgs module uses, so the option value yields
  # byte-identical YAML whichever path the service loads.
  litellmSettingsFormat = pkgs.formats.yaml { };

  # The ChatGPT provider credentials: litellm's chatgpt authenticator
  # (llms/chatgpt/authenticator) resolves CHATGPT_TOKEN_DIR, falling back to
  # `~/.config/litellm/chatgpt`. The fixed account's own HOME (/var/empty)
  # is not writable, so both the unit environment and this login wrapper pin
  # the path inside the state dir; the service reads and refreshes auth.json
  # in place under the same path.
  litellmTokenDir = "${config.services.litellm.stateDir}/chatgpt";

  # Device-flow login for the ChatGPT providers (the mac's
  # `programs.litellm.litellmChatGptLogin` wrapper, pointed at the guest's
  # token dir). Prints a verification URL + code, waits for the human to
  # approve it, then writes auth.json under CHATGPT_TOKEN_DIR. Runs under
  # sudo, so the credentials and token dir are handed to the fixed
  # `litellm` proxy (owner of the state dir) afterwards.
  litellmChatGptLogin = pkgs.writeShellApplication {
    name = "litellm-chatgpt-login";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      export CHATGPT_TOKEN_DIR=${lib.escapeShellArg litellmTokenDir}
      export LITELLM_LOCAL_MODEL_COST_MAP=True

      # Device flow: prints the verification URL + code and waits for the
      # human to approve it, then writes auth.json under CHATGPT_TOKEN_DIR.
      ${
        (pkgs.unstable.python3.withPackages (pythonPackages: [ pythonPackages.litellm ])).interpreter
      } -c 'from litellm.llms.chatgpt.authenticator import Authenticator; Authenticator().get_access_token()'

      # Hand the credentials to the fixed `litellm` proxy (the service
      # reads and refreshes auth.json in place): copy the state dir's owner
      # onto the token dir tree.
      chown -R --reference=${config.services.litellm.stateDir} "${litellmTokenDir}"
    '';
  };

  # The OpenAI Decisions deployment authenticates as the ChatGPT
  # subscription. LiteLLM's chatgpt provider refreshes that OAuth token in
  # auth.json, but a model_list deployment can only read a static
  # `os.environ/OPENAI_API_KEY` at proxy start. This helper materialises the
  # current access token into a root-only environment file: at boot before
  # the proxy starts, and hourly from a timer that restarts the proxy only
  # when the token actually changed. The authenticator runs as the fixed
  # `litellm` account so a refresh keeps auth.json owned and writable by the
  # proxy.
  litellmTokenPython = pkgs.unstable.python3.withPackages (pythonPackages: [
    pythonPackages.litellm
  ]);

  litellmChatGptToken = pkgs.writeShellApplication {
    name = "litellm-chatgpt-token";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.systemd
      (lib.getBin pkgs.util-linux)
      litellmTokenPython
    ];
    text = ''
      set -eu
      umask 077
      token_dir=${lib.escapeShellArg litellmTokenDir}
      token_file=${lib.escapeShellArg "${config.services.litellm.stateDir}/openai.env"}
      tmp=$(mktemp)
      trap 'rm -f "$tmp"' EXIT
      token="$(
        runuser -u litellm -- \
          env CHATGPT_TOKEN_DIR="$token_dir" HOME=${lib.escapeShellArg config.services.litellm.stateDir} \
          ${lib.escapeShellArg litellmTokenPython.interpreter} -c \
          'from litellm.llms.chatgpt.authenticator import Authenticator; print(Authenticator().get_access_token())'
      )"
      if [ -z "$token" ]; then
        echo "litellm-chatgpt-token: authenticator returned an empty token" >&2
        exit 1
      fi
      printf 'OPENAI_API_KEY=%s\n' "$token" > "$tmp"
      if [ -f "$token_file" ] && cmp -s "$tmp" "$token_file"; then
        exit 0
      fi
      install -m 0600 "$tmp" "$token_file"
      rm -f "$tmp"
      trap - EXIT
      if [ "''${1:-}" = "--restart" ]; then
        systemctl try-restart litellm.service
      fi
    '';
  };

  # The generated config directory: the rendered YAML plus both bridge
  # modules is the only config the service loads. LiteLLM's callback loader
  # resolves `callbacks` entries relative to `config.yaml`, so the
  # `litellm_affinity_bridge` module must sit beside the YAML it names; the
  # bridge's sibling import `litellm_session_identity` resolves through
  # PYTHONPATH, which names this same directory. With both modules inside
  # the store path, a missing or unreadable bridge fails the callback import
  # at startup and the health gate fails the unit (no silently unrouted
  # proxy). The YAML is rendered from the option value, so there is no second
  # settings source.
  litellmConfig = pkgs.runCommand "litellm-config" { } ''
    mkdir -p $out
    cp ${litellmSettingsFormat.generate "config.yaml" config.services.litellm.settings} $out/config.yaml
    cp ${./litellm_affinity_bridge.py} $out/litellm_affinity_bridge.py
    cp ${./litellm_session_identity.py} $out/litellm_session_identity.py
  '';

  # ExecStartPost health gate: poll the proxy's own liveness endpoint so
  # the unit only reaches "active (started)" once the HTTP listener is
  # actually answering. Without it systemd counts the process spawn and a
  # hung-but-alive proxy looks started (and fabro would boot against a
  # dead router despite After/Requires ordering). A failing probe fails
  # the start job; the hard Requires=litellm.service then keeps fabro
  # down with it. Budget stays under the default 90s start timeout.
  litellmHealthGate = pkgs.writeShellApplication {
    name = "litellm-health-gate";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.curl
    ];
    text = ''
      attempts=30
      for (( i = 1; i <= attempts; i++ )); do
        if curl -fsS --connect-timeout 2 --max-time 4 -o /dev/null 'http://127.0.0.1:4000/health/liveliness'; then
          exit 0
        fi
        echo "litellm-health-gate: probe $i/$attempts failed, retrying" >&2
        sleep 2
      done
      echo "litellm-health-gate: /health/liveliness never returned 200" >&2
      exit 1
    '';
  };
in
{
  # The nixpkgs module only does spec-setups in ExecStartPre (tiktoken
  # cache seed + UI dir chmod); the health gate lands here as a plain
  # serviceConfig entry since the module exposes no readiness option.
  systemd.services.litellm.serviceConfig.ExecStartPost = lib.getExe litellmHealthGate;

  # Forced: the module's ExecStart points at its own `settingsFormat` YAML,
  # which contains neither the bridge module nor the directory the callback
  # loader resolves against. This override keeps the module's exact command
  # shape (quoted host, package, port) but swaps in the generated directory's
  # config.yaml. The rest of the unit — DynamicUser, StateDirectory,
  # ProtectHome, the health gate above — is unchanged.
  systemd.services.litellm.serviceConfig.ExecStart =
    lib.mkForce "${lib.getExe config.services.litellm.package} --host \"${config.services.litellm.host}\" --port ${toString config.services.litellm.port} --config ${litellmConfig}/config.yaml";

  # The boot-time token materialization: the proxy's static model_list wants
  # OPENAI_API_KEY at start, so the file exists before litellm.service runs.
  systemd.services.litellm-chatgpt-token = {
    description = "Materialize the ChatGPT OAuth token for LiteLLM Decisions";
    wantedBy = [ "multi-user.target" ];
    before = [ "litellm.service" ];
    environment = {
      CHATGPT_TOKEN_DIR = litellmTokenDir;
      LITELLM_LOCAL_MODEL_COST_MAP = "True";
    };
    serviceConfig = {
      Type = "oneshot";
      ExecStart = lib.getExe litellmChatGptToken;
    };
  };

  # The OAuth access token expires; refresh from the authenticator (which
  # rewrites auth.json) and restart the proxy only when the materialized
  # value changed. The static model_list has no hot-reload path for
  # os.environ references.
  systemd.services.litellm-chatgpt-token-refresh = {
    description = "Refresh the LiteLLM ChatGPT token and restart the proxy on change";
    environment = {
      CHATGPT_TOKEN_DIR = litellmTokenDir;
      LITELLM_LOCAL_MODEL_COST_MAP = "True";
    };
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${lib.getExe litellmChatGptToken} --restart";
    };
  };

  systemd.timers.litellm-chatgpt-token-refresh = {
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnCalendar = "hourly";
      Persistent = true;
    };
  };

  # The proxy itself refreshes auth.json on use; propagate that immediately
  # instead of waiting for the hourly fallback timer.
  systemd.paths.litellm-chatgpt-token-refresh = {
    wantedBy = [ "paths.target" ];
    pathConfig.PathChanged = "${litellmTokenDir}/auth.json";
  };

  systemd.services.litellm = {
    wants = [ "litellm-chatgpt-token.service" ];
    after = [ "litellm-chatgpt-token.service" ];
    serviceConfig.EnvironmentFile = lib.mkForce [
      config.sops.templates."litellm-env".path
      "-${config.services.litellm.stateDir}/openai.env"
    ];
  };

  services.litellm = {
    enable = true;
    host = "127.0.0.1";
    port = 4000;

    # LITELLM_MASTER_KEY from the sops template (see default.nix).
    environmentFile = config.sops.templates."litellm-env".path;

    environment = {
      CHATGPT_TOKEN_DIR = litellmTokenDir;

      # The bridge modules live in the generated config directory, beside
      # the rendered config.yaml, so the callback loader resolves the
      # `litellm_affinity_bridge` module it names and the bridge's sibling
      # `litellm_session_identity` import resolves through PYTHONPATH.
      PYTHONPATH = "${litellmConfig}";

      # The store path is read-only; never attempt to write .pyc files into
      # it (LiteLLM imports the callback module at startup).
      PYTHONDONTWRITEBYTECODE = "1";

      # systemd's HOME for this fixed system account is the non-writable
      # /var/empty. litellm's proxy_server imports prisma eagerly, and
      # prisma's DefaultConfig evaluates Path.home() at import time. The
      # state dir is already WorkingDirectory, exists via StateDirectory,
      # and is untouched by ProtectHome, so it is the proxy's writable HOME.
      HOME = config.services.litellm.stateDir;
    };

    settings = {
      # Header forwarding: litellm strips client headers upstream by
      # default. Enabling forward_client_headers_to_llm_api per model group
      # sends the documented allowlist through for those groups only
      # (litellm/proxy/litellm_pre_call_utils.py's _get_forwardable_headers:
      # x-* except x-stainless-*, plus anthropic-beta, never Authorization
      # or content-type). The catalog lists a logical model when any of its
      # deployments' provider requires the client session header, so every
      # sibling — including the ChatGPT sibling of a unified group — gets the
      # same forwarding. OpenCode's Go/Zen gateways need the client's stable
      # x-opencode-session id on the upstream call — fabro attaches it
      # (llm.providers.litellm.default_headers in fabro.nix) and this is
      # what carries it the rest of the way.
      litellm_settings = {
        model_group_settings.forward_client_headers_to_llm_api = catalog.forwardClientHeaders;

        # The session identity bridge: a pre-call hook that derives a stable
        # session id from the forwarded body/header identity and stamps it
        # into the request metadata the router reads for session affinity.
        # The module sits beside the rendered config.yaml in the generated
        # config directory; an import failure fails the proxy start and the
        # health gate, never a silent fallback.
        callbacks = [ "litellm_affinity_bridge.proxy_handler_instance" ];
      };

      # One entry per catalog deployment: a provider-free `model_name`, an
      # explicit `model_info.id` naming the deployment, and an explicit
      # `order` for priority plus `weight` for placement inside an order
      # tier.
      model_list = catalog.modelList;

      # Placement: ordered `simple-shuffle` across the healthy deployments
      # of a logical model, so a new conversation is placed by priority
      # first and weight within the lowest healthy order tier — the OpenAI
      # subscription answers while it is healthy, and OpenCode Go is the
      # fallback. `session_affinity` turns on the router's pin, keyed by
      # logical model and session identity (the header or body key the
      # session bridge resolves); the six-hour TTL is an idle expiry
      # refreshed by every routed request. Pins live in the router's
      # in-process cache, so a gateway restart — which also restarts Fabro
      # via its hard Requires — clears them and the next request is a fresh
      # placement. No `deployment_affinity`, `rpm`, or `tpm` is declared:
      # caller keys and request rates do not influence placement.
      router_settings = {
        routing_strategy = "simple-shuffle";
        optional_pre_call_checks = [ "session_affinity" ];
        deployment_affinity_ttl_seconds = 21600;

        # Failover inside the group: `num_retries = 0` sends the first
        # failure into the async weighted-failover path instead of
        # retrying the same deployment, and `enable_weighted_failover`
        # re-picks a sibling inside the same order tier (the async proxy
        # path is the one that honors it). When the lowest healthy tier
        # fails, the router escalates to the next order — OpenAI
        # subscription to OpenCode Go. `allowed_fails = 0` +
        # `cooldown_time = 60` take a failed deployment out of placement
        # and affinity selection for 60 seconds; `max_fallbacks` is
        # derived from the largest group (`catalog.maxGroupSize - 1`), so
        # the attempt count stays bounded by the group size. No
        # `fallbacks`, `context_window_fallbacks`, or `model_group_alias`
        # is declared, so a retry never crosses a logical model.
        num_retries = 0;
        enable_weighted_failover = true;
        allowed_fails = 0;
        cooldown_time = 60;
        max_fallbacks = catalog.maxGroupSize - 1;
      };
    };
  };

  # The login wrapper ships with the guest (invoked under sudo over SSH;
  # see the wrapper above).
  environment.systemPackages = [ litellmChatGptLogin ];
}
