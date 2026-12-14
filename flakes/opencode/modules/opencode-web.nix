# Reusable OpenCode v1 web console module for the Fabro guest (and fixtures).
#
# The module renders the same DynamicUser systemd service the guest has
# shipped: a pinned OpenCode binary serving the web console on loopback,
# with the declarative config tree reinstalled on every start and a
# health-gate probe. Root supplies the deployment's identity, credentials,
# catalog, and asset selections; a fixture supplies neutral values.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.fabro.opencode;

  opencodeHome = cfg.home;
  opencodeStateDir = "${opencodeHome}/state";
  opencodeConfigDir = "${opencodeHome}/config";
  opencodeDataDir = "${opencodeHome}/share";
  opencodeCacheDir = "${opencodeHome}/cache";

  # Subagent prompts accept either a path or an inline text value.
  promptSource =
    name: value:
    if builtins.isPath value || lib.isStorePath (toString value) then
      value
    else
      pkgs.writeText "opencode-agent-${name}.md" value;

  opencodeAgentsMd = pkgs.writeText "opencode-AGENTS.md" (cfg.agentsMd + "\n\n" + cfg.sddAgentsMd);

  opencodeJsonFormat = pkgs.formats.json { };
  opencodeSettingsValue = {
    "$schema" = "https://opencode.ai/config.json";
    model = "opencode-litellm/${cfg.litellmCatalog.defaultModel}";
    subagent_depth = 10;
    snapshot = false;
    autoupdate = false;
    agent.title.disable = true;
    agent.summary.disable = true;
    lsp.eslint.command = [
      "vscode-eslint-language-server"
      "--stdio"
    ];
    lsp.typescript.command = [
      "typescript-language-server"
      "--stdio"
    ];
    skills.paths = [ ".claude/skills" ];
    permission = {
      bash."*" = "allow";
      external_directory = "allow";
    };
    provider.opencode-litellm = {
      npm = "@ai-sdk/openai-compatible";
      name = "OpenCode (LiteLLM)";
      options = {
        baseURL = cfg.litellmBaseURL;
        apiKey = "{env:LITELLM_MASTER_KEY}";
      };
      inherit (cfg.litellmCatalog) models;
    };
  };
  opencodeSettings = opencodeJsonFormat.generate "opencode.json" opencodeSettingsValue;

  opencodeConfigFiles = {
    "opencode/opencode.json" = opencodeSettings;
    "opencode/AGENTS.md" = opencodeAgentsMd;
  }
  // lib.mapAttrs' (
    name: src: lib.nameValuePair "opencode/agents/${name}.md" (promptSource name src)
  ) cfg.agentPrompts
  // lib.listToAttrs (
    map (skill: lib.nameValuePair "opencode/skills/${skill.name}" skill.source) cfg.skills
  );

  # Git identity + signing for the service (loaded as ~/.gitconfig via
  # HOME). The SSH signing key is installed by ExecStartPre from the
  # systemd credential; ssh-keygen's default signer resolves the .pub
  # path's sibling private key file. URLs are rewritten to HTTPS so the
  # token-based `gh auth git-credential` helper covers every remote.
  opencodeGitconfig = pkgs.writeText "opencode-gitconfig" ''
    [user]
      name = ${cfg.userName}
      email = ${cfg.userEmail}
      signingkey = ${opencodeHome}/.ssh/opencode_signing_key.pub
    [init]
      defaultBranch = main
    [pull]
      rebase = true
    [push]
      autoRemoteSetup = true
    [credential "https://github.com"]
      helper = !gh auth git-credential
    [url "https://github.com/"]
      insteadOf = "git@github.com:"
    [commit]
      gpgsign = true
    [gpg]
      format = ssh
    [branch]
      sort = -committerdate
    [rerere]
      enabled = true
  '';

  # The config tree copied into place on every start. It carries the
  # `opencode/` subdirectory opencode resolves under $XDG_CONFIG_HOME.
  # Root supplies the Fabro workflow, Cocoon diagram skills, and the SDD
  # skills tree; the module only copies what the caller selected.
  opencodeConfig = pkgs.runCommand "opencode-config" { } ''
    mkdir -p $out/opencode/agents $out/opencode/skills
    cp ${opencodeSettings} $out/opencode/opencode.json
    cp ${opencodeAgentsMd} $out/opencode/AGENTS.md
    ${lib.concatStringsSep "\n" (
      lib.mapAttrsToList (
        name: src: "cp ${promptSource name src} $out/opencode/agents/${name}.md"
      ) cfg.agentPrompts
    )}
    ${lib.concatMapStringsSep "\n" (
      skill: "cp -r ${skill.source} $out/opencode/skills/${skill.name}"
    ) cfg.skills}
    ${lib.optionalString (
      cfg.sddSkillsPackage != null
    ) "cp -r ${cfg.sddSkillsPackage}/skills/* $out/opencode/skills/"}
  '';

  # ExecStartPost health gate (same contract as the other guest services):
  # poll the server root so "active" means the listener answers. With
  # OPENCODE_SERVER_PASSWORD set the root demands basic auth, so 401 also
  # counts as listening (the password never enters argv).
  opencodeHealthGate = pkgs.writeShellApplication {
    name = "opencode-health-gate";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.curl
    ];
    text = ''
      attempts=30
      for (( i = 1; i <= attempts; i++ )); do
        code="$(curl -s -o /dev/null -w '%{http_code}' --connect-timeout 2 --max-time 4 'http://127.0.0.1:${toString cfg.port}/' || true)"
        if [ "$code" = "200" ] || [ "$code" = "401" ]; then
          exit 0
        fi
        echo "opencode-health-gate: probe $i/$attempts got ''${code:-none}, retrying" >&2
        sleep 2
      done
      echo "opencode-health-gate: http://127.0.0.1:${toString cfg.port}/ never returned 200 or 401" >&2
      exit 1
    '';
  };

  servicePath = [
    pkgs.git
    pkgs.gh
    pkgs.nix
    pkgs.ripgrep
    pkgs.openssh
  ]
  ++ lib.optional (cfg.ghStackPackage != null) cfg.ghStackPackage
  ++ lib.optional (cfg.sddCli != null) cfg.sddCli
  ++ lib.optional (cfg.ccSddInit != null) cfg.ccSddInit
  ++ cfg.lspPackages;
in
{
  options.fabro.opencode = {
    enable = lib.mkEnableOption "the OpenCode v1 web console systemd service";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.opencode-pinned;
      description = "OpenCode package served by the web console.";
    };

    home = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/opencode";
      description = "Service home and state root.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 4096;
      description = "Loopback port the web console listens on.";
    };

    userName = lib.mkOption {
      type = lib.types.str;
      default = "";
      description = "Git commit author name used by service sessions.";
    };

    userEmail = lib.mkOption {
      type = lib.types.str;
      default = "";
      description = "Git commit author email used by service sessions.";
    };

    environmentFile = lib.mkOption {
      type = lib.types.str;
      default = "/run/secrets/opencode-env";
      description = "Environment file supplying GITHUB_TOKEN, LITELLM_MASTER_KEY, and OPENCODE_SERVER_PASSWORD.";
    };

    signingKeyFile = lib.mkOption {
      type = lib.types.str;
      default = "/run/secrets/opencode-signing-key";
      description = "SSH commit-signing key loaded as the opencode-signing-key systemd credential.";
    };

    litellmBaseURL = lib.mkOption {
      type = lib.types.str;
      default = "http://127.0.0.1:4000/v1";
      description = "Loopback LiteLLM gateway base URL.";
    };

    litellmCatalog = lib.mkOption {
      type = lib.types.attrs;
      default = {
        defaultModel = "fixture-default";
        models = { };
      };
      description = "LiteLLM catalog projection: defaultModel plus a provider-free models attrset.";
    };

    agentsMd = lib.mkOption {
      type = lib.types.lines;
      default = "";
      description = ''
        Guest AGENTS.md content (host rules for the service). The deployment
        supplies `area-agents.lib.instructions.guest`; a fixture supplies its
        own neutral text.
      '';
    };

    sddAgentsMd = lib.mkOption {
      type = lib.types.lines;
      default = "";
      description = "SDD AGENTS.md chunk appended to the guest rules.";
    };

    agentPrompts = lib.mkOption {
      type = lib.types.attrsOf (lib.types.either lib.types.path lib.types.lines);
      default = { };
      description = "Subagent prompt files, keyed by agent name.";
    };

    skills = lib.mkOption {
      type = lib.types.listOf (
        lib.types.submodule {
          options = {
            name = lib.mkOption {
              type = lib.types.str;
              description = "Skill directory name under opencode/skills.";
            };
            source = lib.mkOption {
              type = lib.types.either lib.types.path lib.types.str;
              description = "Skill source directory.";
            };
          };
        }
      );
      default = [ ];
      description = "Skill directories copied into the service config tree, in copy order.";
    };

    sddSkillsPackage = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      description = "Package whose `skills/*` tree is copied into the service config.";
    };

    sddCli = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      description = "cc-sdd CLI package placed on the service PATH.";
    };

    ccSddInit = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      description = "Per-project cc-sdd bootstrap helper placed on the service PATH.";
    };

    ghStackPackage = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      description = "gh-stack package installed as the gh extension and on PATH.";
    };

    lspPackages = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = with pkgs; [
        bash-language-server
        clang-tools
        gopls
        nixd
        pyright
        rubocop
        rust-analyzer
        terraform-ls
        typescript-language-server
        vscode-langservers-extracted
        yaml-language-server
      ];
      description = "LSP servers placed on the service PATH.";
    };

    settings = lib.mkOption {
      type = lib.types.attrs;
      readOnly = true;
      internal = true;
      default = opencodeSettingsValue;
      description = "Rendered OpenCode settings (opencode.json content).";
    };

    configFiles = lib.mkOption {
      type = lib.types.attrsOf (lib.types.either lib.types.path lib.types.lines);
      readOnly = true;
      internal = true;
      default = opencodeConfigFiles;
      description = "Rendered config-tree entries (settings, AGENTS.md, agent prompts, skills).";
    };

    configTree = lib.mkOption {
      type = lib.types.package;
      readOnly = true;
      internal = true;
      default = opencodeConfig;
      description = "Rendered declarative OpenCode config tree (settings, AGENTS.md, agents, skills).";
    };
  };

  config = lib.mkIf cfg.enable {
    systemd.services.opencode = {
      description = "OpenCode v1 server (web console + API)";
      wantedBy = [ "multi-user.target" ];

      # Soft dependency: a stopped litellm should not take opencode down
      # (unlike fabro's hard requires); unbounded retries surface the
      # downgraded provider as per-request failures until litellm returns.
      after = [ "litellm.service" ];
      wants = [ "litellm.service" ];

      environment = {
        HOME = opencodeHome;
        XDG_CONFIG_HOME = opencodeConfigDir;
        XDG_DATA_HOME = opencodeDataDir;
        XDG_CACHE_HOME = opencodeCacheDir;
        XDG_STATE_HOME = opencodeStateDir;
        OPENCODE_EXPERIMENTAL_LSP_TOOL = "true";
        OPENCODE_DISABLE_LSP_DOWNLOAD = "true";
        OPENCODE_DISABLE_CLAUDE_CODE_SKILLS = "true";
      };

      path = servicePath;

      serviceConfig = {
        DynamicUser = true;

        StateDirectory = [
          "opencode"
          "opencode/workspace"
        ];
        WorkingDirectory = "${opencodeHome}/workspace";

        EnvironmentFile = cfg.environmentFile;
        LoadCredential = "opencode-signing-key:${cfg.signingKeyFile}";

        ExecStartPre = [
          # Runtime scaffolding the state dir does not provide (idempotent;
          # runs as the service user).
          "${pkgs.coreutils}/bin/mkdir -p ${opencodeHome}/.ssh ${opencodeDataDir}/gh/extensions"

          # Declarative-wins config: wipe and re-copy the tree each start.
          # The pre-chmod makes the previous copy's parent writable (the
          # store modes are read-only, including the top-level directory);
          # the post-chmod restores owner-write on the fresh tree so runtime
          # settings writes succeed and the next start can wipe it.
          "-${pkgs.coreutils}/bin/chmod -R u+w ${opencodeConfigDir}"
          "${pkgs.coreutils}/bin/rm -rf ${opencodeConfigDir}"
          "${pkgs.coreutils}/bin/cp -r ${cfg.configTree} ${opencodeConfigDir}"
          "${pkgs.coreutils}/bin/chmod -R u+w ${opencodeConfigDir}"
        ]
        ++
          lib.optional (cfg.ghStackPackage != null)
            "${pkgs.coreutils}/bin/ln -sfn ${cfg.ghStackPackage}/bin ${opencodeDataDir}/gh/extensions/gh-stack"
        ++ [
          "${pkgs.coreutils}/bin/install -m 0644 ${opencodeGitconfig} ${opencodeHome}/.gitconfig"

          # Install the signing key from the credential and derive its
          # .pub (ssh-keygen resolves the .pub path's sibling private key;
          # the redirect needs a shell — systemd does not provide one).
          # Single quotes keep systemd from expanding $CREDENTIALS_DIRECTORY
          # itself; bash expands it from the service environment.
          "${pkgs.bash}/bin/bash -c '${pkgs.coreutils}/bin/install -m 0600 \"$CREDENTIALS_DIRECTORY/opencode-signing-key\" ${opencodeHome}/.ssh/opencode_signing_key && ${pkgs.openssh}/bin/ssh-keygen -y -f ${opencodeHome}/.ssh/opencode_signing_key > ${opencodeHome}/.ssh/opencode_signing_key.pub'"
        ];

        ExecStart = "${cfg.package}/bin/opencode serve --hostname 127.0.0.1 --port ${toString cfg.port}";
        ExecStartPost = lib.getExe opencodeHealthGate;

        Restart = "on-failure";
        RestartSec = 5;
        LimitNOFILE = 65536;

        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectKernelLogs = true;
        ProtectKernelModules = true;
        ProtectKernelTunables = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
        ];
        ReadWritePaths = [ opencodeHome ];
      };
    };
  };
}
