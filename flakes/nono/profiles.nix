# Reusable nono profiles for other tools. Profiles are plain nono JSON
# documents: a consumer can pass the rendered file directly to
# `nono run --profile <file> -- <tool>`.
{ lib }:
let
  runtimeGroups = [
    "node_runtime"
    "rust_runtime"
    "python_runtime"
    "user_caches_macos"
    "user_caches_linux"
    "nix_runtime"
    "unlink_protection"
  ];

  # Pi state plus a private temp directory. The XDG entries match the Pi
  # Home Manager wrapper in flakes/pi; the legacy paths stay for default Pi.
  statePaths = [
    "$HOME/.pi/agent"
    "$XDG_CONFIG_HOME/pi"
    "$XDG_CACHE_HOME/pi"
    "$XDG_STATE_HOME/pi"
    "$TMPDIR/pi-agent"
  ];

  sensitiveDirectories = [
    "$HOME/.1password"
    "$HOME/.aws"
    "$HOME/.azure"
    "$HOME/.config/gcloud"
    "$HOME/.config/gh"
    "$HOME/.config/git"
    "$HOME/.config/op"
    "$HOME/.docker"
    "$HOME/.gnupg"
    "$HOME/.kube"
    "$HOME/.ssh"
    "$HOME/Library/Application Support/1Password"
    "$HOME/Library/Keychains"
  ];

  requiredEnvironmentNames = [
    "AGENTMEMORY_SECRET"
    "AGENTMEMORY_URL"
    "COLORTERM"
    "HOME"
    "LANG"
    "LC_ALL"
    "LC_CTYPE"
    "LOGNAME"
    "NIX_SSL_CERT_FILE"
    "NO_COLOR"
    "PATH"
    "PI_*"
    "SHELL"
    "SSL_CERT_FILE"
    "TERM"
    "TERM_PROGRAM"
    "TMPDIR"
    "USER"
    "XDG_CACHE_HOME"
    "XDG_CONFIG_HOME"
    "XDG_DATA_HOME"
    "XDG_STATE_HOME"
  ];

  deniedEnvironmentNames = [
    "AI_GATEWAY_API_KEY"
    "ANTHROPIC_*"
    "AWS_*"
    "AZURE_*"
    "CLOUDFLARE_*"
    "COPILOT_*"
    "GEMINI_API_KEY"
    "GOOGLE_*"
    "GROQ_API_KEY"
    "OPENAI_API_KEY"
    "OPENROUTER_API_KEY"
    "SSH_AUTH_SOCK"
    "XAI_API_KEY"
  ];

  postures = {
    pi-audit = {
      description = "pi-audit compatibility profile with unrestricted diagnostic egress";
      networkBlock = false;
      processMode = "allow_same_sandbox";
      workspaceAccess = "readwrite";
    };
    pi-managed = {
      description = "pi-managed coding profile awaiting a validated runtime provider host";
      networkBlock = true;
      processMode = "allow_same_sandbox";
      workspaceAccess = "readwrite";
    };
    pi-review = {
      description = "pi-review profile with a read-only workspace and isolated process control";
      networkBlock = true;
      processMode = "isolated";
      workspaceAccess = "read";
    };
  };

  mkProfile =
    name:
    let
      posture = postures.${name};
    in
    {
      extends = [ "default" ];
      meta = {
        inherit name;
        version = "1.0.0-pi-agent.2";
        inherit (posture) description;
        author = "DWSR, adapted from nolabs-ai/pi 0.2.0";
      };
      groups.include = runtimeGroups;
      security = {
        signal_mode = posture.processMode;
        process_info_mode = posture.processMode;
        ipc_mode = "shared_memory_only";
        capability_elevation = false;
      };
      filesystem = {
        allow = statePaths;
        read = [ ];
        deny = sensitiveDirectories;
      };
      network = {
        block = posture.networkBlock;
        allow_domain = [ ];
        open_port = [
          8080
          3111
        ];
        listen_port = [ ];
      };
      environment = {
        allow_vars = requiredEnvironmentNames;
        deny_vars = deniedEnvironmentNames;
      };
      workdir.access = posture.workspaceAccess;
    };

  # The published profile at
  # https://registry.nono.sh/packages/nolabs-ai/pi (package v0.2.2, artifact
  # sha256 165341179f5b2f5d8a7c01235059bef534e08d8592369c1987584776cd02e2c6),
  # vendored under its local name so a custom profile can extend "pi".
  registryProfiles = {
    pi = builtins.fromJSON (builtins.readFile ./profiles/pi.json);
  };

  # Extends the vendored official Pi profile with the documented Codex-style
  # device-auth OAuth capture setup so login token responses stay phantom-only
  # inside the sandbox.
  customProfiles = {
    pi-oauth = {
      extends = [ "pi" ];
      meta = {
        name = "pi-oauth";
        version = "1.0.0";
        description = "Pi profile with sandboxed Codex OAuth device-auth capture";
        author = "DWSR";
      };
      filesystem.allow = [
        "$HOME/.codex-nono-oauth"
        "$HOME/.agents"
      ];
      environment = {
        deny_vars = [
          "CODEX_*"
          "OPENAI_*"
        ];
        set_vars.CODEX_HOME = "$HOME/.codex-nono-oauth";
      };
      network = {
        block = false;
        allow_domain = [ ];
        tls_intercept.ca_env_vars = [ "CODEX_CA_CERTIFICATE" ];
      };
      credential_providers.codex_openai = {
        type = "oauth_capture";
        token_endpoints = [
          {
            host = "https://auth.openai.com";
            path = "/api/accounts/deviceauth/token";
            response_fields = [
              {
                path = "access_token";
                kind = "opaque";
              }
              {
                path = "refresh_token";
                kind = "opaque";
              }
              {
                path = "id_token";
                kind = "jwt";
              }
            ];
            request_body = "form";
            request_nonce_fields = [ "refresh_token" ];
          }
          {
            host = "https://auth.openai.com";
            path = "/oauth/token";
            response_fields = [
              {
                path = "access_token";
                kind = "opaque";
              }
              {
                path = "refresh_token";
                kind = "opaque";
              }
              {
                path = "id_token";
                kind = "jwt";
              }
            ];
            request_body = "form";
            request_nonce_fields = [ "refresh_token" ];
          }
        ];
        api_hosts = [
          "https://api.openai.com"
          "https://auth.openai.com"
          "https://chatgpt.com"
        ];
        credential_store = {
          type = "file_json";
          path = "$HOME/.codex-nono-oauth/auth.json";
          phantom_fields = [
            "tokens.id_token"
            "tokens.access_token"
            "tokens.refresh_token"
          ];
        };
        helpers = {
          status = [
            "codex"
            "login"
            "status"
          ];
          login = [
            "codex"
            "login"
          ];
          logout = [
            "codex"
            "logout"
          ];
        };
      };
      credential_routes = [
        {
          name = "codex_openai_oauth";
          provider = "codex_openai";
        }
      ];
    };
  };
in
(lib.genAttrs (builtins.attrNames postures) mkProfile) // registryProfiles // customProfiles
