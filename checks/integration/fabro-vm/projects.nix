# Console and software-factory project assertions for the actual Fabro guest:
# the `iii` console Compose project (pinned ade worker on loopback 3113) and
# the software-factory Compose project (llm-router, provider-openai, state,
# session-manager, queue, context-manager, harness, worktree, workflow, cron,
# github, ide, kanban, and the judge pair routed through the loopback LiteLLM
# proxy),
# with the evaluated project values they compare against. The function takes
# the evaluated `nixosConfigurations.fabro-vm.config` and its package set;
# `default.nix` composes this family after the Tailscale network family and
# before the OpenCode web and sandbox families, preserving the original
# assertion order, and `flake.nix` keeps the `fabro-vm-guest-eval` selector.
{ pkgs }:
{
  guest,
  guestPkgs,
}:
let
  inherit (pkgs) lib;
  consoleExecStart = guest.systemd.services.iii-console.serviceConfig.ExecStart or "";
  consoleCompose = guest.fabro.iiiConsole.composeConfig or { };
  consoleContainer = consoleCompose.containers.ade or { };
  consoleRun = consoleContainer.scripts.run or "";
  expectedConsoleExecStart = lib.escapeShellArgs [
    (lib.getExe guest.fabro.iii.package)
    "compose"
    "--engine"
    guest.fabro.iiiConsole.engineUrl
    "--namespace"
    "console"
    "--up"
    "-f"
    "/var/lib/iii-console/console/worker-compose.yaml"
  ];
  factoryExecStart = guest.systemd.services.iii-software-factory.serviceConfig.ExecStart or "";
  factoryCompose = guest.fabro.iiiSoftwareFactory.composeConfig or { };
  factoryContainers = factoryCompose.containers or { };
  factoryRouter = factoryContainers.llm-router or { };
  factoryProvider = factoryContainers.provider-openai or { };
  factoryState = factoryContainers.state or { };
  factorySessionManager = factoryContainers.session-manager or { };
  factoryQueue = factoryContainers.queue or { };
  factoryContextManager = factoryContainers.context-manager or { };
  factoryHarness = factoryContainers.harness or { };
  factoryWorktree = factoryContainers.worktree or { };
  factoryWorkflow = factoryContainers.workflow or { };
  factoryCron = factoryContainers.cron or { };
  factoryGithub = factoryContainers.github or { };
  factoryIde = factoryContainers.ide or { };
  factoryKanban = factoryContainers.kanban or { };
  factoryJudge = factoryContainers.judge or { };
  factoryJudgeOpenai = factoryContainers.judge-openai or { };
  factoryRouterOverride = factoryRouter.config_override or { };
  factoryRouterProviders = factoryRouterOverride.providers or { };
  factoryRouterOpenai = factoryRouterProviders.openai or { };
  factoryGithubOverride = factoryGithub.config_override or { };
  factoryIdeOverride = factoryIde.config_override or { };
  factoryKanbanOverride = factoryKanban.config_override or { };
  factoryJudgeOverride = factoryJudge.config_override or { };
  factoryJudgeOpenaiOverride = factoryJudgeOpenai.config_override or { };
  factoryStateAdapter = factoryState.config_override.adapter or { };
  factorySessionManagerAdapter = factorySessionManager.config_override.adapter or { };
  factoryQueueAdapter = factoryQueue.config_override.adapter or { };
  factoryHarnessOverride = factoryHarness.config_override or { };
  factoryWorktreeOverride = factoryWorktree.config_override or { };
  expectedFactoryExecStart = lib.escapeShellArgs [
    (lib.getExe guest.fabro.iii.package)
    "compose"
    "--engine"
    guest.fabro.iiiSoftwareFactory.engineUrl
    "--namespace"
    "software-factory"
    "--up"
    "-f"
    "/var/lib/iii-software-factory/software-factory/worker-compose.yaml"
  ];
in
[
  (
    # The console project unit (configurations/fabro-vm/
    # iii-console.nix): one Compose project named `console` with the
    # pinned ade worker, connected to the existing loopback engine
    # and bound to loopback with state under /var/lib/iii-console.
    assert lib.assertMsg (
      guest.systemd.services ? iii-console
    ) "fabro-vm: systemd.services.iii-console must be defined (the ADE console project).";
    assert lib.assertMsg
      (
        builtins.elem "iii.service" (guest.systemd.services.iii-console.requires or [ ])
        && builtins.elem "iii.service" (guest.systemd.services.iii-console.after or [ ])
        && builtins.elem "iii.service" (guest.systemd.services.iii-console.partOf or [ ])
      )
      "fabro-vm: iii-console.service must require, start after, and restart with iii.service (the engine it connects to).";
    assert lib.assertMsg (guest.systemd.services.iii-console.serviceConfig.DynamicUser or false
    ) "fabro-vm: the iii-console service must run as a DynamicUser.";
    assert lib.assertMsg (
      guest.systemd.services.iii-console.serviceConfig.StateDirectory or [ ] == [ "iii-console" ]
    ) "fabro-vm: the iii-console service must own /var/lib/iii-console via StateDirectory.";
    assert lib.assertMsg (consoleExecStart == expectedConsoleExecStart)
      "fabro-vm: iii-console ExecStart must run `iii compose --engine <loopback> --namespace console --up -f /var/lib/iii-console/console/worker-compose.yaml` against the existing engine, got '${consoleExecStart}'.";
    assert lib.assertMsg
      (lib.hasInfix
        (builtins.unsafeDiscardStringContext "${guest.fabro.iiiConsole.projectDirectory}/console")
        (builtins.unsafeDiscardStringContext (guest.systemd.services.iii-console.preStart or ""))
      )
      "fabro-vm: iii-console must copy the generated project out of the read-only store before Compose writes its lock file.";
    assert lib.assertMsg ((guest.fabro.iiiConsole.host or "") == "127.0.0.1")
      "fabro-vm: fabro.iiiConsole.host must be the loopback address 127.0.0.1, got '${
        toString (guest.fabro.iiiConsole.host or null)
      }'.";
    assert lib.assertMsg ((guest.fabro.iiiConsole.port or null) == 3113)
      "fabro-vm: fabro.iiiConsole.port must be 3113, got '${
        toString (guest.fabro.iiiConsole.port or null)
      }'.";
    assert lib.assertMsg ((consoleCompose.namespace or "") == "console")
      "fabro-vm: the iii console Compose project must be named/namespace `console`, got '${
        toString (consoleCompose.namespace or null)
      }'.";
    assert lib.assertMsg (
      (consoleContainer.worker or "") == "path://."
      && (consoleContainer.required or false)
      && (consoleContainer.restart or "") == "always"
    ) "fabro-vm: the console project must declare the ade path worker as required with restart=always.";
    assert lib.assertMsg
      (
        lib.hasInfix "--http-host 127.0.0.1" consoleRun
        && lib.hasInfix "--http-port 3113" consoleRun
        && lib.hasInfix "--url ${guest.fabro.iiiConsole.engineUrl}" consoleRun
      )
      "fabro-vm: the ade worker must bind loopback 127.0.0.1:3113 and connect to ${guest.fabro.iiiConsole.engineUrl}, got '${consoleRun}'.";
    assert lib.assertMsg (toString guest.fabro.iiiConsole.package == toString guestPkgs.iii-workers.ade)
      "fabro-vm: fabro.iiiConsole.package must be the pinned pkgs.iii-workers.ade package, got '${toString guest.fabro.iiiConsole.package}'.";
    assert lib.assertMsg (lib.hasInfix "III_COMPOSE_STATE_DIR=/var/lib/iii-console" (
      lib.concatStringsSep " " (guest.systemd.services.iii-console.serviceConfig.Environment or [ ])
    )) "fabro-vm: iii-console must keep Compose state under /var/lib/iii-console.";
    assert lib.assertMsg (builtins.any
      (package: lib.hasPrefix "bash" (package.pname or package.name or ""))
      (guest.systemd.services.iii-console.path or [ ])
    ) "fabro-vm: iii-console must put bash on PATH so Compose can run scripts.run through sh -c.";
    # The software-factory Compose project (configurations/fabro-vm/
    # iii-software-factory.nix): llm-router + provider-openai +
    # state + session-manager + queue + context-manager + harness + worktree
    # + workflow + cron + github + ide + kanban + the judge pair, connected
    # to the existing loopback engine and routed through the loopback LiteLLM
    # proxy.
    assert lib.assertMsg (
      guest.systemd.services ? iii-software-factory
    ) "fabro-vm: systemd.services.iii-software-factory must be defined (the llm-router project).";
    assert lib.assertMsg
      (
        builtins.elem "iii.service" (guest.systemd.services.iii-software-factory.requires or [ ])
        && builtins.elem "iii.service" (guest.systemd.services.iii-software-factory.after or [ ])
        && builtins.elem "iii.service" (guest.systemd.services.iii-software-factory.partOf or [ ])
      )
      "fabro-vm: iii-software-factory.service must require, start after, and restart with iii.service (the engine it connects to).";
    assert lib.assertMsg
      (
        builtins.elem "litellm.service" (guest.systemd.services.iii-software-factory.after or [ ])
        && builtins.elem "litellm.service" (guest.systemd.services.iii-software-factory.wants or [ ])
      )
      "fabro-vm: iii-software-factory.service must start after and want litellm.service (the gateway it routes to).";
    assert lib.assertMsg (guest.systemd.services.iii-software-factory.serviceConfig.DynamicUser or false
    ) "fabro-vm: the iii-software-factory service must run as a DynamicUser.";
    assert lib.assertMsg
      (
        (guest.systemd.services.iii-software-factory.serviceConfig.StateDirectory or [ ])
        == [ "iii-software-factory" ]
      )
      "fabro-vm: the iii-software-factory service must own /var/lib/iii-software-factory via StateDirectory.";
    assert lib.assertMsg
      (
        guest.systemd.services.iii-software-factory.serviceConfig.EnvironmentFile
        == guest.sops.templates."iii-software-factory-env".path
      )
      "fabro-vm: iii-software-factory.service must consume the sops iii-software-factory-env template (OPENAI_API_KEY for provider-openai/judge-openai and GH_TOKEN for the github worker).";
    assert lib.assertMsg (factoryExecStart == expectedFactoryExecStart)
      "fabro-vm: iii-software-factory ExecStart must run `iii compose --engine <loopback> --namespace software-factory --up -f /var/lib/iii-software-factory/software-factory/worker-compose.yaml` against the existing engine, got '${factoryExecStart}'.";
    assert lib.assertMsg
      (lib.hasInfix
        (builtins.unsafeDiscardStringContext "${guest.fabro.iiiSoftwareFactory.projectDirectory}/software-factory")
        (builtins.unsafeDiscardStringContext (guest.systemd.services.iii-software-factory.preStart or ""))
      )
      "fabro-vm: iii-software-factory must copy the generated project out of the read-only store before Compose writes its lock file.";
    assert lib.assertMsg ((factoryCompose.namespace or "") == "software-factory")
      "fabro-vm: the iii software-factory Compose project must be named/namespace `software-factory`, got '${
        toString (factoryCompose.namespace or null)
      }'.";
    assert lib.assertMsg ((factoryRouter.worker or "") == "path://./llm-router")
      "fabro-vm: the software-factory project must declare llm-router as the path worker path://./llm-router.";
    assert lib.assertMsg ((factoryProvider.worker or "") == "path://./provider-openai")
      "fabro-vm: the software-factory project must declare provider-openai as the path worker path://./provider-openai.";
    assert lib.assertMsg (
      (factoryState.worker or "") == "path://./state"
    ) "fabro-vm: the software-factory project must declare state as the path worker path://./state.";
    assert lib.assertMsg ((factorySessionManager.worker or "") == "path://./session-manager")
      "fabro-vm: the software-factory project must declare session-manager as the path worker path://./session-manager.";
    assert lib.assertMsg (
      (factoryQueue.worker or "") == "path://./queue"
    ) "fabro-vm: the software-factory project must declare queue as the path worker path://./queue.";
    assert lib.assertMsg ((factoryContextManager.worker or "") == "path://./context-manager")
      "fabro-vm: the software-factory project must declare context-manager as the path worker path://./context-manager.";
    assert lib.assertMsg ((factoryHarness.worker or "") == "path://./harness")
      "fabro-vm: the software-factory project must declare harness as the path worker path://./harness.";
    assert lib.assertMsg ((factoryWorktree.worker or "") == "path://./worktree")
      "fabro-vm: the software-factory project must declare worktree as the path worker path://./worktree.";
    assert lib.assertMsg ((factoryWorkflow.worker or "") == "path://./workflow")
      "fabro-vm: the software-factory project must declare workflow as the path worker path://./workflow.";
    assert lib.assertMsg (
      (factoryCron.worker or "") == "path://./cron"
    ) "fabro-vm: the software-factory project must declare cron as the path worker path://./cron.";
    assert lib.assertMsg (
      (factoryGithub.worker or "") == "path://./github"
    ) "fabro-vm: the software-factory project must declare github as the path worker path://./github.";
    assert lib.assertMsg (
      (factoryIde.worker or "") == "path://./ide"
    ) "fabro-vm: the software-factory project must declare ide as the path worker path://./ide.";
    assert lib.assertMsg (
      (factoryKanban.worker or "") == "path://./kanban"
    ) "fabro-vm: the software-factory project must declare kanban as the path worker path://./kanban.";
    assert lib.assertMsg (
      (factoryJudge.worker or "") == "path://./judge"
    ) "fabro-vm: the software-factory project must declare judge as the path worker path://./judge.";
    assert lib.assertMsg ((factoryJudgeOpenai.worker or "") == "path://./judge-openai")
      "fabro-vm: the software-factory project must declare judge-openai as the path worker path://./judge-openai.";
    assert lib.assertMsg (
      (factoryRouter.required or false)
      && (factoryProvider.required or false)
      && (factoryState.required or false)
      && (factorySessionManager.required or false)
      && (factoryQueue.required or false)
      && (factoryContextManager.required or false)
      && (factoryHarness.required or false)
      && (factoryWorktree.required or false)
      && (factoryWorkflow.required or false)
      && (factoryCron.required or false)
      && (factoryGithub.required or false)
      && (factoryIde.required or false)
      && (factoryKanban.required or false)
      && (factoryJudge.required or false)
      && (factoryJudgeOpenai.required or false)
      && (factoryRouter.restart or "") == "always"
      && (factoryProvider.restart or "") == "always"
      && (factoryState.restart or "") == "always"
      && (factorySessionManager.restart or "") == "always"
      && (factoryQueue.restart or "") == "always"
      && (factoryContextManager.restart or "") == "always"
      && (factoryHarness.restart or "") == "always"
      && (factoryWorktree.restart or "") == "always"
      && (factoryWorkflow.restart or "") == "always"
      && (factoryCron.restart or "") == "always"
      && (factoryGithub.restart or "") == "always"
      && (factoryIde.restart or "") == "always"
      && (factoryKanban.restart or "") == "always"
      && (factoryJudge.restart or "") == "always"
      && (factoryJudgeOpenai.restart or "") == "always"
    ) "fabro-vm: the software-factory workers must be required with restart=always.";
    assert lib.assertMsg ((factoryRouter.config_name or "") == "llm-router")
      "fabro-vm: the llm-router container must own the `llm-router` configuration entry (config_name), got '${
        toString (factoryRouter.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryJudge.config_name or "") == "judge")
      "fabro-vm: the judge container must own the `judge` configuration entry (config_name), got '${
        toString (factoryJudge.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryJudgeOpenai.config_name or "") == "judge-openai")
      "fabro-vm: the judge-openai container must own the `judge-openai` configuration entry (config_name), got '${
        toString (factoryJudgeOpenai.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryGithub.config_name or "") == "github")
      "fabro-vm: the github container must own the `github` configuration entry (config_name), got '${
        toString (factoryGithub.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryIde.config_name or "") == "shell")
      "fabro-vm: the ide container must own upstream's `shell` configuration entry (config_name), got '${
        toString (factoryIde.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryKanban.config_name or "") == "kanban")
      "fabro-vm: the kanban container must own the `kanban` configuration entry (config_name), got '${
        toString (factoryKanban.config_name or null)
      }'.";
    assert lib.assertMsg
      ((factoryGithubOverride.gh_executable or "") == lib.getExe guest.fabro.iiiSoftwareFactory.ghPackage)
      "fabro-vm: the github container must pin gh_executable to lib.getExe ghPackage, got '${
        toString (factoryGithubOverride.gh_executable or null)
      }'.";
    assert lib.assertMsg ((factoryIdeOverride.fs.allow_unjailed or false) == true)
      "fabro-vm: the ide worker must explicitly opt in to unjailed host access; the systemd unit is the boundary.";
    assert lib.assertMsg
      ((factoryIdeOverride.turns.data_dir or "") == "/var/lib/iii-software-factory/shell/turns")
      "fabro-vm: the ide worker must persist turn history at /var/lib/iii-software-factory/shell/turns (not the per-start project copy), got '${
        toString (factoryIdeOverride.turns.data_dir or null)
      }'.";
    assert lib.assertMsg
      ((factoryKanbanOverride.data_path or "") == "/var/lib/iii-software-factory/kanban")
      "fabro-vm: the kanban worker must persist its board at /var/lib/iii-software-factory/kanban (not the per-start project copy), got '${
        toString (factoryKanbanOverride.data_path or null)
      }'.";
    assert lib.assertMsg ((factoryRouterOverride.default_provider or "") == "openai")
      "fabro-vm: the llm-router entry override must default to the `openai` provider (provider-openai behind LiteLLM).";
    assert lib.assertMsg ((factoryJudgeOverride.provider or "") == "openai")
      "fabro-vm: the judge entry override must default to the `openai` provider (judge-openai behind LiteLLM).";
    assert lib.assertMsg ((factoryJudgeOpenaiOverride.model or "") == "gpt-6-luna-decisions")
      "fabro-vm: the judge-openai entry override must select the gateway-only gpt-6-luna-decisions model, got '${
        toString (factoryJudgeOpenaiOverride.model or null)
      }'.";
    assert lib.assertMsg
      (
        (guest.fabro.iiiSoftwareFactory.litellmDecisionsApiUrl or "")
        == "http://127.0.0.1:4000/v1/decisions"
      )
      "fabro-vm: litellmDecisionsApiUrl must be LiteLLM's Decisions endpoint http://127.0.0.1:4000/v1/decisions, got '${
        toString (guest.fabro.iiiSoftwareFactory.litellmDecisionsApiUrl or null)
      }'.";
    assert lib.assertMsg
      ((factoryRouterOpenai.api_url or "") == "http://127.0.0.1:4000/v1/chat/completions")
      "fabro-vm: the llm-router openai provider slice must point at LiteLLM's Chat Completions endpoint http://127.0.0.1:4000/v1/chat/completions, got '${
        toString (factoryRouterOpenai.api_url or null)
      }'.";
    assert lib.assertMsg (!(factoryRouterOpenai ? api_key))
      "fabro-vm: the llm-router openai provider slice must not embed an api_key; the LiteLLM master key arrives as OPENAI_API_KEY from the sops template.";
    assert lib.assertMsg ((factorySessionManager.config_name or "") == "session-manager")
      "fabro-vm: the session-manager container must own the `session-manager` configuration entry (config_name), got '${
        toString (factorySessionManager.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryQueue.config_name or "") == "queue")
      "fabro-vm: the queue container must own the `queue` configuration entry (config_name), got '${
        toString (factoryQueue.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryContextManager.config_name or "") == "context-manager")
      "fabro-vm: the context-manager container must own the `context-manager` configuration entry (config_name), got '${
        toString (factoryContextManager.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryHarness.config_name or "") == "harness")
      "fabro-vm: the harness container must own the `harness` configuration entry (config_name), got '${
        toString (factoryHarness.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryWorktree.config_name or "") == "worktree")
      "fabro-vm: the worktree container must own the `worktree` configuration entry (config_name), got '${
        toString (factoryWorktree.config_name or null)
      }'.";
    assert lib.assertMsg ((factoryWorkflow.config_name or "") == "workflow")
      "fabro-vm: the workflow container must own the `workflow` configuration entry (config_name), got '${
        toString (factoryWorkflow.config_name or null)
      }'.";
    assert lib.assertMsg
      (
        (factoryStateAdapter.name or "") == "kv"
        && (factoryStateAdapter.config.store_method or "") == "file_based"
        && (factoryStateAdapter.config.file_path or "") == "/var/lib/iii-software-factory/state"
      )
      "fabro-vm: the state worker must persist its kv store at /var/lib/iii-software-factory/state (not the per-start project copy).";
    assert lib.assertMsg
      (
        (factorySessionManagerAdapter.name or "") == "fs"
        &&
          (factorySessionManagerAdapter.config.data_dir or "")
          == "/var/lib/iii-software-factory/session-manager"
      )
      "fabro-vm: the session-manager worker must persist its transcript at /var/lib/iii-software-factory/session-manager (not the per-start project copy).";
    assert lib.assertMsg
      (
        (factoryQueueAdapter.name or "") == "builtin"
        && (factoryQueueAdapter.config.store_method or "") == "file_based"
        && (factoryQueueAdapter.config.file_path or "") == "/var/lib/iii-software-factory/queue"
      )
      "fabro-vm: the queue worker must persist its builtin store at /var/lib/iii-software-factory/queue (not the per-start project copy).";
    assert lib.assertMsg
      (
        (factoryHarnessOverride.projects_file_path or "")
        == "/var/lib/iii-software-factory/harness-projects.json"
      )
      "fabro-vm: the harness worker must persist its project file under /var/lib/iii-software-factory (not the per-start project copy).";
    assert lib.assertMsg
      ((factoryWorktreeOverride.worktree_root or "") == "/var/lib/iii-software-factory/worktrees")
      "fabro-vm: the worktree worker must persist its worktrees at /var/lib/iii-software-factory/worktrees (not the per-start project copy), got '${
        toString (factoryWorktreeOverride.worktree_root or null)
      }'.";
    assert lib.assertMsg
      (
        toString guest.fabro.iiiSoftwareFactory.llmRouterPackage
        == toString guestPkgs.iii-workers.llm-router
        &&
          toString guest.fabro.iiiSoftwareFactory.providerOpenaiPackage
          == toString guestPkgs.iii-workers.provider-openai
        && toString guest.fabro.iiiSoftwareFactory.statePackage == toString guestPkgs.iii-workers.state
        &&
          toString guest.fabro.iiiSoftwareFactory.sessionManagerPackage
          == toString guestPkgs.iii-workers.session-manager
        && toString guest.fabro.iiiSoftwareFactory.queuePackage == toString guestPkgs.iii-workers.queue
        &&
          toString guest.fabro.iiiSoftwareFactory.contextManagerPackage
          == toString guestPkgs.iii-workers.context-manager
        && toString guest.fabro.iiiSoftwareFactory.harnessPackage == toString guestPkgs.iii-workers.harness
        &&
          toString guest.fabro.iiiSoftwareFactory.worktreePackage == toString guestPkgs.iii-workers.worktree
        &&
          toString guest.fabro.iiiSoftwareFactory.workflowPackage == toString guestPkgs.iii-workers.workflow
        && toString guest.fabro.iiiSoftwareFactory.cronPackage == toString guestPkgs.iii-workers.cron
        && toString guest.fabro.iiiSoftwareFactory.githubPackage == toString guestPkgs.iii-workers.github
        && toString guest.fabro.iiiSoftwareFactory.idePackage == toString guestPkgs.iii-workers.ide
        && toString guest.fabro.iiiSoftwareFactory.kanbanPackage == toString guestPkgs.iii-workers.kanban
        && toString guest.fabro.iiiSoftwareFactory.ghPackage == toString guestPkgs.gh
        && toString guest.fabro.iiiSoftwareFactory.judgePackage == toString guestPkgs.iii-workers.judge
        &&
          toString guest.fabro.iiiSoftwareFactory.judgeOpenaiPackage == toString guestPkgs.judgeOpenAiLitellm
      )
      "fabro-vm: fabro.iiiSoftwareFactory must use the pinned pkgs.iii-workers.{llm-router,provider-openai,state,session-manager,queue,context-manager,harness,worktree,workflow,cron,github,ide,kanban,judge} packages, pkgs.gh, and the source-built pkgs.judgeOpenAiLitellm.";
    assert lib.assertMsg
      (lib.hasInfix ("GH_TOKEN" + "=") guest.sops.templates."iii-software-factory-env".content)
      "fabro-vm: the iii-software-factory-env template must export GH_TOKEN for the github worker's child gh processes.";
    assert lib.assertMsg (lib.hasInfix "III_COMPOSE_STATE_DIR=/var/lib/iii-software-factory" (
      lib.concatStringsSep " " (
        guest.systemd.services.iii-software-factory.serviceConfig.Environment or [ ]
      )
    )) "fabro-vm: iii-software-factory must keep Compose state under /var/lib/iii-software-factory.";
    assert lib.assertMsg
      (builtins.any (package: lib.hasPrefix "bash" (package.pname or package.name or "")) (
        guest.systemd.services.iii-software-factory.path or [ ]
      ))
      "fabro-vm: iii-software-factory must put bash on PATH so Compose can run scripts.run through sh -c.";
    assert lib.assertMsg
      (
        builtins.any (package: lib.hasPrefix "coreutils" (package.pname or package.name or "")) (
          guest.systemd.services.iii-software-factory.path or [ ]
        )
        && builtins.any (package: lib.hasPrefix "git" (package.pname or package.name or "")) (
          guest.systemd.services.iii-software-factory.path or [ ]
        )
      )
      "fabro-vm: iii-software-factory must put coreutils and git on PATH for the ide worker's child commands.";
    true
  )
]
