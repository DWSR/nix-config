# The `software-factory` iii Compose project on the fabro host: the first
# project worker is the pinned `llm-router` binary (flakes/fabro-vm/overlays/iii-workers.nix),
# configured to route through the loopback LiteLLM proxy. LiteLLM is
# OpenAI-compatible, so the provider is the pinned `provider-openai` worker
# pointed at LiteLLM's Chat Completions endpoint (`/v1/chat/completions`; any
# endpoint not ending in `/responses` selects that wire format). The project
# also runs the pinned `state` worker, which llm-router and provider-openai
# need for their registry, catalog, and registration-token state, and the
# pinned `github` worker, which exposes the GitHub CLI as typed `github::*`
# functions. The github worker shells out to the pinned `gh` package: its
# absolute store path is the container's `gh_executable` setting, and the
# GitHub PAT reaches each child gh process as `GH_TOKEN` from the sops
# `iii-software-factory-env` template. PR webhooks stay disabled (the upstream
# default), so the project does not run the `http` worker; the `queue` worker
# is included for the durable harness turn queue and workflow jobs, and the
# `cron` worker for scheduled functions.
#
# The `session-manager` worker is the durable conversation store: an
# append-only, typed transcript with the `session::*` functions and
# `session::on-*` events. Its `session-manager` configuration entry pins the
# JSONL store under the state directory instead of the per-start project
# copy.
#
# The harness triple: the pinned `queue` worker hosts the durable function
# queues, the pinned `context-manager` worker does token budgeting and
# compaction over llm-router, and the pinned `harness` worker is the durable
# turn loop that wires session-manager, context-manager, and llm-router into
# an agent. Harness fails its own startup unless the queue worker can define
# its `harness-turn` queue, so queue starts first; context-manager is a soft
# dependency and is included for the full loop. The queue's builtin file
# store and the harness project file are pinned under the state directory,
# while the per-session transcript stays in session-manager.
#
# The `worktree` worker manages the git worktrees agents work in: mint,
# claim, and track them per repository, then land branches through a per-repo
# FIFO queue after a rebase and test gate. It reads state, drives the queue's
# `worktree-land` jobs, observes cron for its prune sweep, and runs the test
# gate through the ide worker's `shell::exec`. Its `worktree` configuration
# entry pins the worktree root under the state directory; git comes from the
# unit PATH.
#
# The `workflow` worker is the deterministic DAG orchestrator over harness
# turns: it persists run state in state, fans nodes out as child harness
# sessions with deterministic ids, and uses the queue for its tick and notify
# jobs plus cron for scheduling. It starts after the harness it drives and
# reads the `workflow` configuration entry.
#
# The project also runs the pinned `kanban` worker: a file-backed board whose
# `kanban::*` functions and `kanban::on-change`/`kanban::on-comment` events
# back the factory's tickets. Its settings live in the `kanban` configuration
# entry.
#
# The pinned `ide` worker (upstream's renamed `shell` worker) hosts the
# `shell::*` exec/filesystem functions and the `coder::*` helpers. Upstream
# registers its configuration entry as `shell`, so the container keeps that
# entry id and explicitly opts in to the worker's unjailed host mode: the
# systemd unit (ProtectSystem=strict, ProtectHome) is the boundary, and its
# per-session turn history is pinned under the state directory. The unit PATH
# carries coreutils and git for the worker's child commands.
#
# The same project runs the evaluation pair: the pinned `judge` hub and a
# source-built `judge-openai` provider whose fixed OpenAI Decisions endpoint
# is patched to LiteLLM's `/v1/decisions` (flakes/fabro-vm/overlays/iii.nix). judge-openai
# authenticates to LiteLLM with the unit's `OPENAI_API_KEY` (the LiteLLM
# master key); the gateway owns the upstream ChatGPT subscription token.
# The hub's default provider is `openai`, so callers reach it through
# `judge::evaluate` without a per-session picker.
#
# The pinned `ade` worker is the iii console: the web UI for the same engine,
# serving loopback 127.0.0.1:3113. It used to run as its own `console` Compose
# project (iii-console.nix); it now runs here, so the whole factory including
# its UI is one project with one unit and one state directory. ADE's local
# seed is a generated config file (`data_dir` absolute so the workspace layout
# does not fall back to the read-only Compose `III_COMPOSE_DIR`); the
# `--http-host`/`--http-port` flags keep the bind on loopback even if the
# stored configuration entry carries another value. The tailnet still reaches
# the console only through the `svc:iii-console` Tailscale Serve handler
# (configurations/fabro-vm/tailscale.nix).
#
# The project is generated as `software-factory/worker-compose.yaml` and
# started with `--engine` pointing at the loopback engine from `iii.service`,
# so Compose connects to the existing engine instead of owning a second one.
# Every worker is a `path://` container executing a Nix-pinned package
# directly, so Compose never resolves the worker registry or downloads an
# artifact at runtime.
#
# llm-router reads its settings from the engine's `llm-router` configuration
# entry, not from a file. The entry's provider slice (the LiteLLM `api_url`)
# is supplied as the container's `config_override`, delivered to the
# configuration worker before the worker starts. The provider credential is
# deliberately absent from the entry: provider-openai falls back to the
# `OPENAI_API_KEY` variable read in llm-router's process, which the unit takes
# from the sops `iii-software-factory-env` template (the LiteLLM master key,
# mapped to the provider's expected variable). No secret enters the store.
#
# Runtime state lives in the systemd state directory
# `/var/lib/iii-software-factory`: Compose's per-project state
# (`III_COMPOSE_STATE_DIR`), the copied `software-factory` project (so Compose
# can write `worker-compose.lock` beside the compose file), the state worker's
# file-backed `kv` store at `/var/lib/iii-software-factory/state`, the
# session-manager transcript at
# `/var/lib/iii-software-factory/session-manager`, the queue's builtin file
# store at `/var/lib/iii-software-factory/queue`, the harness project file at
# `/var/lib/iii-software-factory/harness-projects.json`, the ide worker's
# turn history at `/var/lib/iii-software-factory/shell/turns`, the kanban
# worker's `board.json` at `/var/lib/iii-software-factory/kanban`, and the ADE
# console's workspace at `/var/lib/iii-software-factory/data/ade`. Every
# default `data/*` path is
# relative to `III_COMPOSE_DIR`, which is re-copied on every start; the
# absolute paths keep the state across restarts.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.iii.softwareFactory;
  stateDir = "iii-software-factory";
  configFormat = pkgs.formats.yaml { };

  # ADE's local seed: the first registration of the `software-factory-ade`
  # configuration entry copies these values. `data_dir` is absolute so the
  # workspace layout does not fall back to the read-only Compose
  # `III_COMPOSE_DIR`. The entry id is namespace-derived, so it is a fresh
  # registration: the retired `console` project's `console-ade` entry keeps
  # pointing at the now-unused /var/lib/iii-console.
  adeConfigFile = configFormat.generate "ade-config.yaml" {
    http_host = "127.0.0.1";
    http_port = 3113;
    data_dir = "/var/lib/${stateDir}/data/ade";
  };

  # One empty directory per path:// worker: Compose requires the directory to
  # exist and runs the worker from it; `scripts.run` is the pinned executable.
  workerDirectories = [
    "llm-router"
    "provider-openai"
    "state"
    "session-manager"
    "queue"
    "context-manager"
    "harness"
    "worktree"
    "workflow"
    "cron"
    "github"
    "kanban"
    "ide"
    "judge"
    "judge-openai"
    "ade"
  ];

  composeConfig = {
    namespace = "software-factory";
    startup_timeout = "60s";
    stop_timeout = "10s";

    containers = {
      state = {
        worker = "path://./state";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        scripts.run = lib.getExe cfg.statePackage;
        # Persist the kv store under the state directory, not the per-start
        # project copy in III_COMPOSE_DIR.
        config_override = {
          adapter = {
            name = "kv";
            config = {
              store_method = "file_based";
              file_path = "/var/lib/${stateDir}/state";
            };
          };
        };
      };

      # The queue worker provides the durable function queues the harness and
      # workflows use. Its builtin adapter keeps a file-backed store so queued
      # turns and jobs survive a restart; the path is absolute because the
      # default `data/queue` is relative to the per-start project copy.
      queue = {
        worker = "path://./queue";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        config_name = "queue";
        scripts.run = lib.getExe cfg.queuePackage;
        config_override = {
          adapter = {
            name = "builtin";
            config = {
              store_method = "file_based";
              file_path = "/var/lib/${stateDir}/queue";
              save_interval_ms = 5000;
            };
          };
        };
      };

      llm-router = {
        worker = "path://./llm-router";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [ "state" ];
        # The router reads this exact entry id (`III_CONFIG_NAME`); without an
        # explicit name Compose would use `software-factory-llm-router`.
        config_name = "llm-router";
        scripts.run = lib.getExe cfg.llmRouterPackage;
        # Maps merge onto the stored entry. The credential stays out: the
        # router resolves provider-openai's `OPENAI_API_KEY` fallback from its
        # process environment (the sops template on the unit).
        config_override = {
          default_provider = "openai";
          providers.openai.api_url = cfg.litellmApiUrl;
        };
      };

      provider-openai = {
        worker = "path://./provider-openai";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [
          "state"
          "llm-router"
        ];
        scripts.run = lib.getExe cfg.providerOpenaiPackage;
      };

      # context-manager is harness's soft dependency: it turns the raw
      # transcript into a model-ready context with token counting, function
      # result pruning, and compaction. It reads llm-router, so it starts
      # after the router and its provider have registered.
      context-manager = {
        worker = "path://./context-manager";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [
          "llm-router"
          "provider-openai"
        ];
        config_name = "context-manager";
        scripts.run = lib.getExe cfg.contextManagerPackage;
      };

      # The session-manager worker is the durable conversation store the
      # agent loop writes through. Its `session-manager` configuration entry
      # pins the append-only JSONL store under the state directory instead of
      # the per-start project copy in III_COMPOSE_DIR.
      session-manager = {
        worker = "path://./session-manager";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        config_name = "session-manager";
        scripts.run = lib.getExe cfg.sessionManagerPackage;
        config_override = {
          adapter = {
            name = "fs";
            config.data_dir = "/var/lib/${stateDir}/session-manager";
          };
        };
      };

      # The harness worker is the durable turn loop. It wires session-manager,
      # context-manager, and llm-router into an agent and needs the queue
      # worker's `harness-turn` queue before it reports ready. It also uses
      # the ide worker's shell surface, state for durable run data, cron for
      # its pending-call sweep, and the openai provider behind llm-router. Its
      # project file is pinned under the state directory.
      harness = {
        worker = "path://./harness";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [
          "state"
          "cron"
          "queue"
          "llm-router"
          "provider-openai"
          "session-manager"
          "context-manager"
          "ide"
        ];
        config_name = "harness";
        scripts.run = lib.getExe cfg.harnessPackage;
        config_override.projects_file_path = "/var/lib/${stateDir}/harness-projects.json";
      };

      # The worktree worker mints and tracks git worktrees per repository and
      # lands branches through the queue's `worktree-land` jobs. It needs
      # state, the queue, cron for its prune sweep, and the ide worker's
      # shell for the land test gate. The worktree root is absolute so the
      # checkouts survive the per-start project copy.
      worktree = {
        worker = "path://./worktree";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [
          "state"
          "queue"
          "cron"
          "ide"
        ];
        config_name = "worktree";
        scripts.run = lib.getExe cfg.worktreePackage;
        config_override.worktree_root = "/var/lib/${stateDir}/worktrees";
      };

      # The workflow worker orchestrates deterministic DAG runs over harness
      # turns. It starts after the harness, queue, cron, and state it drives,
      # and reads the `workflow` configuration entry for its inject_guidance
      # switch.
      workflow = {
        worker = "path://./workflow";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [
          "state"
          "queue"
          "cron"
          "harness"
        ];
        config_name = "workflow";
        scripts.run = lib.getExe cfg.workflowPackage;
      };

      # The cron worker hosts `cron::on-tick`, so factory functions can run on
      # schedules without the http/queue webhook path.
      cron = {
        worker = "path://./cron";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        scripts.run = lib.getExe cfg.cronPackage;
      };

      # The github worker exposes gh as typed github::* functions. It resolves
      # the pinned gh package from this absolute path and inherits GH_TOKEN
      # from the unit environment for its child gh processes.
      github = {
        worker = "path://./github";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        # Upstream's configuration entry is `github`; without this name
        # Compose would use `software-factory-github`.
        config_name = "github";
        scripts.run = lib.getExe cfg.githubPackage;
        config_override.gh_executable = lib.getExe cfg.ghPackage;
      };

      # The ide worker hosts `shell::*` exec/filesystem and `coder::*`
      # helpers. Upstream registers its configuration entry as `shell`;
      # without this name Compose would use `software-factory-ide`. The
      # worker requires an explicit unjailed opt-in, and its turn history
      # must live under the state directory rather than the per-start project
      # copy.
      ide = {
        worker = "path://./ide";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        config_name = "shell";
        scripts.run = lib.getExe cfg.idePackage;
        config_override = {
          fs.allow_unjailed = true;
          turns.data_dir = "/var/lib/${stateDir}/shell/turns";
        };
      };

      # The kanban worker hosts the file-backed board and its `kanban::*`
      # ticket functions. The board's settings are the `kanban` configuration
      # entry; `data_path` is absolute because the default `data/kanban` is
      # relative to the per-start project copy in III_COMPOSE_DIR.
      kanban = {
        worker = "path://./kanban";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        # Upstream's configuration entry is `kanban`; without this name
        # Compose would use `software-factory-kanban`.
        config_name = "kanban";
        scripts.run = lib.getExe cfg.kanbanPackage;
        config_override.data_path = "/var/lib/${stateDir}/kanban";
      };

      # The judge hub forwards typed Noul/Choice/Score questions to the
      # selected judge-<provider> worker. The default provider is the
      # `judge-openai` worker below; the provider is started first so the
      # hub has a registered target by the time callers arrive.
      judge = {
        worker = "path://./judge";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [ "judge-openai" ];
        # The hub reads the `judge` configuration entry (`III_CONFIG_NAME`);
        # without this name Compose would use `software-factory-judge`.
        config_name = "judge";
        scripts.run = lib.getExe cfg.judgePackage;
        config_override.provider = "openai";
      };

      # `judge-openai` is built from the pinned 0.4.1 source with its fixed
      # OpenAI Decisions endpoint patched to LiteLLM's `/v1/decisions`
      # (flakes/fabro-vm/overlays/iii.nix). It authenticates to the loopback proxy with the
      # LiteLLM master key from the unit's sops environment; LiteLLM owns
      # the upstream ChatGPT subscription token.
      judge-openai = {
        worker = "path://./judge-openai";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [ "state" ];
        # The provider reads its `judge-openai` configuration entry; the
        # model is the gateway-only Decisions logical model.
        config_name = "judge-openai";
        scripts.run = lib.getExe cfg.judgeOpenaiPackage;
        config_override.model = "gpt-6-luna-decisions";
      };

      # The ade worker is the iii console. It reads its settings from the
      # generated seed file rather than a `config_override`: ADE seeds the
      # `software-factory-ade` configuration entry from it on first
      # registration. The explicit host/port flags keep the HTTP bind on
      # loopback even if the stored entry carries another value.
      ade = {
        worker = "path://./ade";
        required = true;
        restart = "always";
        startup_timeout = "60s";
        start_after = [
          "llm-router"
          "provider-openai"
        ];
        scripts.run = lib.escapeShellArgs [
          (lib.getExe cfg.adePackage)
          "--config"
          (toString adeConfigFile)
          "--url"
          cfg.engineUrl
          "--http-host"
          "127.0.0.1"
          "--http-port"
          "3113"
        ];
        environment.III_CONSOLE_ONBOARDING_AUTO_OPEN = "false";
      };
    };
  };

  # The project name is the resolved compose-file directory's name, so the
  # generated `software-factory/` directory is what makes this the
  # `software-factory` project.
  project = pkgs.runCommand "iii-software-factory-project" { } ''
    mkdir -p "$out/software-factory"
    ${lib.concatMapStringsSep "\n" (
      name: ''mkdir -p "$out/software-factory/${name}"''
    ) workerDirectories}
    cp ${configFormat.generate "worker-compose.yaml" composeConfig} "$out/software-factory/worker-compose.yaml"
  '';

  # Compose writes `worker-compose.lock` beside the compose file, so the
  # project cannot run from the read-only store path. Each start copies the
  # generated `software-factory/` project into the writable state directory.
  runtimeProject = "/var/lib/${stateDir}/software-factory";
in
{
  options.iii.softwareFactory = {
    llmRouterPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.llm-router;
      description = ''
        Pinned llm-router worker package executed by the generated
        `software-factory` Compose project.
      '';
    };

    providerOpenaiPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.provider-openai;
      description = ''
        Pinned provider-openai worker package that plugs the OpenAI-compatible
        LiteLLM endpoint into llm-router.
      '';
    };

    statePackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.state;
      description = ''
        Pinned state worker package backing llm-router's registry and the
        provider registration tokens.
      '';
    };

    sessionManagerPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.session-manager;
      description = ''
        Pinned session-manager worker package hosting the durable conversation
        store and its `session::*` functions and events.
      '';
    };

    queuePackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.queue;
      description = ''
        Pinned queue worker package hosting the durable function queues used
        by the harness and workflows.
      '';
    };

    contextManagerPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.context-manager;
      description = ''
        Pinned context-manager worker package providing token budgeting,
        pruning, and compaction over llm-router.
      '';
    };

    harnessPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.harness;
      description = ''
        Pinned harness worker package providing the durable agent turn loop.
      '';
    };

    worktreePackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.worktree;
      description = ''
        Pinned worktree worker package managing per-repository git worktrees
        and their land queue.
      '';
    };

    workflowPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.workflow;
      description = ''
        Pinned workflow worker package orchestrating deterministic DAG runs
        over harness turns.
      '';
    };

    cronPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.cron;
      description = ''
        Pinned cron worker package hosting `cron::on-tick` schedules.
      '';
    };

    githubPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.github;
      description = ''
        Pinned github worker package exposing the GitHub CLI as typed
        `github::*` functions.
      '';
    };

    idePackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.ide;
      description = ''
        Pinned ide worker package hosting the `shell::*` exec/filesystem
        functions and `coder::*` helpers (upstream's renamed shell worker).
      '';
    };

    ghPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.gh;
      description = ''
        GitHub CLI the github worker shells out to. The absolute store path is
        supplied as the worker's `gh_executable` setting.
      '';
    };

    kanbanPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.kanban;
      description = ''
        Pinned kanban worker package hosting the file-backed board
        (`kanban::*` functions and change/comment events).
      '';
    };

    judgePackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.judge;
      description = ''
        Pinned `judge` hub worker package forwarding typed evaluations to a
        registered `judge-<provider>` worker.
      '';
    };

    judgeOpenaiPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.judgeOpenAiLitellm;
      description = ''
        Source-built `judge-openai` provider whose fixed Decisions endpoint is
        compiled as LiteLLM's `/v1/decisions` URL (flakes/fabro-vm/overlays/iii.nix).
      '';
    };

    adePackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.iii-workers.ade;
      description = ''
        Pinned `ade` worker package executed by the generated
        `software-factory` Compose project: the iii console served on
        loopback 127.0.0.1:3113.
      '';
    };

    litellmDecisionsApiUrl = lib.mkOption {
      type = lib.types.str;
      default = "http://${config.services.litellm.host}:${toString config.services.litellm.port}/v1/decisions";
      description = ''
        LiteLLM Decisions endpoint the default `judgeOpenaiPackage` was built
        against. Overriding this URL requires overriding the package too.
      '';
    };

    engineUrl = lib.mkOption {
      type = lib.types.str;
      default = "ws://${config.iii.engine.host}:${toString config.iii.engine.port}";
      description = ''
        Existing iii engine WebSocket URL the Compose project connects to.
      '';
    };

    litellmApiUrl = lib.mkOption {
      type = lib.types.str;
      default = "http://${config.services.litellm.host}:${toString config.services.litellm.port}/v1/chat/completions";
      description = ''
        Full LiteLLM Chat Completions endpoint llm-router's `openai` provider
        slice points at. provider-openai derives `/v1/models` discovery from
        this URL.
      '';
    };

    projectDirectory = lib.mkOption {
      type = lib.types.path;
      readOnly = true;
      default = project;
      description = ''
        Read-only store path holding the generated `software-factory` project
        and its `worker-compose.yaml`.
      '';
    };

    composeConfig = lib.mkOption {
      type = lib.types.attrs;
      readOnly = true;
      default = composeConfig;
      description = ''
        Read-only `software-factory` Compose project rendered into
        {option}`iii.softwareFactory.projectDirectory`.
      '';
    };
  };

  config = {
    assertions = [
      {
        assertion =
          (cfg.judgeOpenaiPackage.passthru.endpoint or cfg.litellmDecisionsApiUrl)
          == cfg.litellmDecisionsApiUrl;
        message = "iii.softwareFactory: litellmDecisionsApiUrl must match the endpoint compiled into judgeOpenaiPackage (${
          toString (cfg.judgeOpenaiPackage.passthru.endpoint or "<unknown>")
        }).";
      }
    ];

    systemd.services.iii-software-factory = {
      description = "iii software-factory project (llm-router and judge routed through LiteLLM)";
      wantedBy = [ "multi-user.target" ];
      after = [
        "iii.service"
        "litellm.service"
      ];
      requires = [ "iii.service" ];
      wants = [ "litellm.service" ];
      # Restart the project when the engine is restarted (a plain Requires
      # stops the project with the engine but does not bring it back).
      partOf = [ "iii.service" ];
      # Compose runs each container's `scripts.run` through `sh -c`; the
      # default unit PATH has no shell, so the pinned binaries die at spawn
      # with ENOENT before they are executed. bashInteractive supplies
      # the bin/sh those scripts need; coreutils and git give the ide
      # worker's child commands the ordinary host tools.
      path = [
        pkgs.bashInteractive
        pkgs.coreutils
        pkgs.gitMinimal
      ];
      # A bounded start limit ends a permanently broken project in `failed`
      # instead of retrying forever at RestartSec=2.
      unitConfig.StartLimitIntervalSec = 120;
      unitConfig.StartLimitBurst = 5;
      # Compose keeps the project lock beside the compose file, so copy the
      # generated project into the state directory first. `cp -r` keeps the
      # store's 0555/0444 modes, so restore the write bit on every start:
      # Compose cannot create worker-compose.lock in a read-only directory,
      # and a later start's `rm -rf` cannot unlink the file inside it.
      preStart = ''
        ${lib.getExe' pkgs.coreutils "chmod"} -R u+w ${runtimeProject} 2>/dev/null || true
        ${lib.getExe' pkgs.coreutils "rm"} -rf ${runtimeProject}
        ${lib.getExe' pkgs.coreutils "cp"} -r ${cfg.projectDirectory}/software-factory ${runtimeProject}
        ${lib.getExe' pkgs.coreutils "chmod"} -R u+w ${runtimeProject}
      '';
      serviceConfig = {
        # Compose does not send sd_notify readiness; it starts its workers and
        # supervises them as child processes.
        Type = "simple";
        ExecStart = lib.escapeShellArgs [
          (lib.getExe config.iii.engine.package)
          "compose"
          "--engine"
          cfg.engineUrl
          "--namespace"
          "software-factory"
          "--up"
          "-f"
          "${runtimeProject}/worker-compose.yaml"
        ];

        DynamicUser = true;
        StateDirectory = [ stateDir ];
        WorkingDirectory = "/var/lib/${stateDir}";

        # OPENAI_API_KEY (the LiteLLM master key) for provider-openai's
        # credential fallback and judge-openai's proxy authentication, and
        # GH_TOKEN (the GitHub PAT) for the github worker's child gh
        # processes; systemd reads the root-only sops template before dropping
        # to the dynamic user.
        EnvironmentFile = config.sops.templates."iii-software-factory-env".path;

        # Compose reads its state root from III_COMPOSE_STATE_DIR; the state
        # worker's kv store is pinned absolutely in the compose config.
        Environment = [
          "HOME=/var/lib/${stateDir}"
          "III_COMPOSE_STATE_DIR=/var/lib/${stateDir}"
          "III_TELEMETRY_ENABLED=false"
        ];

        Restart = "always";
        RestartSec = 2;

        NoNewPrivileges = true;
        PrivateTmp = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        RestrictAddressFamilies = [
          "AF_UNIX"
          "AF_INET"
          "AF_INET6"
          "AF_NETLINK"
        ];
        ReadWritePaths = [ "/var/lib/${stateDir}" ];
      };
    };
  };
}
