{
  inputs,
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (config.home.mcp) readKeychainSecret;
in
{
  imports = [
    # Local override of inputs.op-shell-plugins.hmModules.default to silence
    # the `programs.zsh.initExtra is deprecated` home-manager warning until
    # upstream migrates to `initContent`. See op-shell-plugins.nix for details.
    ./op-shell-plugins.nix

    ../../../home-manager/common
    inputs.area-mcp.homeManagerModules.mcp
    ./deskflow.nix
    ./fabro-cli.nix
    ./git.nix
    ./litellm.nix
    inputs.area-rex.homeManagerModules.default
    ./sqlite-backup.nix
  ];

  disabledModules = [
    # Replaced by ./op-shell-plugins.nix above.
    "${inputs.op-shell-plugins}/nix/home-manager.nix"
  ];

  home = {
    stateVersion = "26.05";

    packages = with pkgs; [
      # The App Store Tailscale app bundles its CLI only inside the app
      # bundle; expose it on PATH with TAILSCALE_BE_CLI=1 so non-interactive
      # calls never launch the GUI instead of printing CLI output.
      (writeShellScriptBin "tailscale" ''
        export TAILSCALE_BE_CLI=1
        exec ${lib.escapeShellArg config.home.tailscaleServe.cliPath} "$@"
      '')
      butane
      fastmail-mcp
      flyctl
      ghq
      git-issue-tracker
      hcloud
      kagimcp
      nh
      slack-mcp-server
      vfkit
      wireshark
    ];

    mcp = {
      githubToken = readKeychainSecret "mcp-github-token";

      gitMcpSigning = {
        enable = true;
        identityLabel = "git-mcp-Brandons-MacBook-Pro";
        ctkPublicKeyHash = "1369125950525141027de79370edc83f4f38cd9a";
        sshPublicKey = "sk-ecdsa-sha2-nistp256@openssh.com AAAAInNrLWVjZHNhLXNoYTItbmlzdHAyNTZAb3BlbnNzaC5jb20AAAAIbmlzdHAyNTYAAABBBLn2sYSgv7JkEHM8P9AiF/ol5L9TQRqyTT9VNoARiUNHFpuuxUmmXjkPHRM1bC/OaCUKFbK29Ew1I9G0ra7QyssAAAAEc3NoOg==";
        sshFingerprint = "SHA256:O5RAWRtioDIJp8b8X4276kiZNrqz2qTdszTfkk1cc8I";
        githubSigningKeyRegistered = true;
      };

      keychainSecrets = {
        "mcp-github-token" = "op://Private/GitHub/Tokens/Full Control";
        "mcp-kagi-token" = "op://Private/Kagi/API Token";
        "mcp-fastmail-token" = "op://Private/Fastmail/API Tokens/mcp";
        "mcp-fastmail-username" = "op://Private/Fastmail/username";
        "mcp-fastmail-caldav-password" = "op://Private/Fastmail/App Passwords/MCP";
        "mcp-beeper-token" = "op://Private/Beeper/Desktop API Access Tokens/mcphub";
        "mcp-hangops-xoxc" = "op://Private/HangOps/Tokens/xoxc";
        "mcp-hangops-xoxd" = "op://Private/HangOps/Tokens/xoxd";
        "agentmemory-bearer" = "op://Private/AgentMemory/Bearer";
        # Fabro dev-token login credential (the VM's dev-token auth pair is
        # the same 1Password item — secrets/fabro-vm.yaml SESSION_SECRET
        # + FABRO_DEV_TOKEN). The fabro-login wrapper
        # (configurations/personal/home-manager/fabro-cli.nix) reads it
        # from the Keychain and runs the one-time `fabro auth login`
        # exchange against svc:fabro.
        "fabro-dev-token" = "op://Private/Fabro/Dev Token";
        # mcpproxy daemon bearer (its `${env:MCP_PROXY_API_KEY}` top-level
        # api_key; formerly a bridge-owned non-1Password entry that the
        # 1Password sync silently dropped — now an ordinary item). One-time
        # seeding: copy the deployed value out of the Keychain
        # (`security find-generic-password -s mcpproxy -a mcpproxy-api-key -w`)
        # into the 1Password item, then run the sync as usual.
        "mcpproxy-api-key" = "op://Private/MCP Proxy/API Key";
        # OpenCode subscription API key (one key covers both the Go
        # subscription catalog and Zen pay-as-you-go). Sourced from
        # OpenCode Console; if opencode on this host is already connected,
        # the same key lives in ~/.local/share/opencode/auth.json.
        "opencode-api-key" = "op://Private/OpenCode/API Key";
        # LiteLLM master key: the `Authorization: Bearer` value every local
        # consumer presents to the host's gateway. The same 1Password item
        # backs the fabro-vm guest's LITELLM_MASTER_KEY sops template, so the
        # two gateways share one credential. Read by
        # configurations/personal/home-manager/litellm.nix.
        "litellm-master-key" = "op://Private/LiteLLM/Master Key";
      };

      # gh CLI auth token. Reuses the same PAT as mcp-github-token because
      # both consumers need the same GitHub repo / read scopes; the PAT is
      # already provisioned for mcphub's github MCP server. If you ever
      # need a separately-scoped gh CLI token, point this at a distinct
      # 1P item.
      ghAuthToken = "op://Private/GitHub/Tokens/Full Control";

      # Expose the same GitHub PAT to Nix as `access-tokens = github.com=…`
      # so `nix` / `darwin-rebuild` can fetch `github:` flake inputs and
      # tarballs without rate-limiting/auth failures. Reuses the existing
      # `mcp-github-token` secret; the sops bridge renders it into
      # /etc/nix/nix.conf.d/github-access-token.conf at activation.
      nixAccessTokenSecret = "mcp-github-token";

      extraServers = {
        kagi = {
          command = "${pkgs.kagimcp}/bin/kagimcp";
          env.KAGI_API_KEY = readKeychainSecret "mcp-kagi-token";
        };

        fastmail = {
          command = "${pkgs.fastmail-mcp}/bin/fastmail-mcp";
          env = {
            FASTMAIL_API_TOKEN = readKeychainSecret "mcp-fastmail-token";
            FASTMAIL_CALDAV_USERNAME = readKeychainSecret "mcp-fastmail-username";
            FASTMAIL_CALDAV_PASSWORD = readKeychainSecret "mcp-fastmail-caldav-password";
          };
        };

        grep-app = {
          command = "${pkgs.grep-app-mcp}/bin/grep-app-mcp";
        };

        ast-grep = {
          command = "${pkgs.ast-grep-mcp}/bin/ast-grep-mcp";
        };

        gh-stack-mcp = {
          command = "${pkgs.gh-stack-mcp}/bin/gh-stack-mcp";
        };

        # Rex docs + Discord community commentary (rendered docs, changelog,
        # archived threads) published by Superlogical. Remote streamable-HTTP
        # upstream behind Discord OAuth; mcpproxy runs the OAuth login flow on
        # first use, so no `oauth` block or secret is declared here. Named
        # `superlogical` per upstream docs so it does not collide with the Rex
        # CLI/skills.
        superlogical = {
          type = "streamable-http";
          url = "https://www.superlogical.com/rex/community-mcp";
        };

        beeper = {
          type = "http";
          url = "http://localhost:23373/v0/mcp";
          headers = {
            Authorization = "Bearer " + readKeychainSecret "mcp-beeper-token";
          };
        };

        slack-hangops = {
          command = "${pkgs.slack-mcp-server}/bin/slack-mcp-server";
          env = {
            SLACK_MCP_XOXC_TOKEN = readKeychainSecret "mcp-hangops-xoxc";
            SLACK_MCP_XOXD_TOKEN = readKeychainSecret "mcp-hangops-xoxd";
            SLACK_MCP_ENABLED_TOOLS = lib.strings.concatStringsSep "," [
              "conversations_history"
              "conversations_replies"
              "conversations_add_message"
              "reactions_add"
              "reactions_remove"
              "attachment_get_data"
              "conversations_search_messages"
              "channels_list"
              "usergroups_list"
              "usergroups_me"
              "usergroups_create"
              "usergroups_update"
              "usergroups_users_update"
            ];
          };
        };
      };
    };
  };

  programs.agentmemory = {
    enable = true;
    dataDir = "${config.xdg.dataHome}/agentmemory";
    runtimeDir = "${config.home.homeDirectory}/.agentmemory";
    logDir = "${config.home.homeDirectory}/Library/Logs/agentmemory";
    bearerReference = "agentmemory-bearer";
  };

  # Rex installs the `rex` CLI, the xterm-rex terminfo entry, the ssh guard
  # (programs.ssh is enabled by the home-base ssh module), the agent skill stub
  # at ~/.agents/skills/rex, and the macOS app bundle. `services.rex` stays off
  # because it is a systemd user service; the app runs the server on macOS.
  programs.rex = {
    enable = true;
    app.enable = true;
  };

  programs.ssh = {
    settings = {
      "192.168.1.1" = {
        User = "root";
        IdentitiesOnly = true;
        IdentityFile = "~/.ssh/unifi.pub";
        SetEnv.TERM = "xterm-256color";

        PasswordAuthentication = "no";
        HostKeyAlgorithms = "+ssh-rsa";
      };

      "192.168.1.69" = {
        User = "root";
        SetEnv.TERM = "xterm-256color";
        PasswordAuthentication = "yes";
      };
    };
  };

  programs.atuin.settings.sync_address = "https://atuin.mcnama.family";

  programs._1password-shell-plugins = {
    enable = true;

    plugins = with pkgs; [
      flyctl
      gh
      hcloud
    ];
  };

}
