# LiteLLM workload assertions for the actual Fabro guest: the proxy's
# environment and fixed account, its `litellm` database and role separation,
# the package with its generated Prisma client, the schema-initialization
# chain (postgresql -> postgresql-setup -> postgres-bootstrap ->
# litellm-db-init -> postgres-grants -> litellm), the ChatGPT token helper,
# and the gateway routing/model-list contract. The functions take the
# evaluated `nixosConfigurations.fabro-vm.config`, its package set, and the
# LiteLLM catalog projection; `default.nix` composes the environment segment
# before the shared Postgres family and the remaining assertions after it,
# preserving the original assertion order, and `flake.nix` keeps the
# `fabro-vm-guest-eval` selector.
{ pkgs }:
{
  mkLitellmEnvironmentAssertions =
    { guest }:
    [
      (pkgs.lib.assertMsg
        (
          guest.systemd.services.litellm.serviceConfig.EnvironmentFile == [
            guest.sops.templates."litellm-env".path
            "-${guest.services.litellm.stateDir}/openai.env"
          ]
        )
        "fabro-vm: the litellm service must load LITELLM_MASTER_KEY from the sops template and the optional ChatGPT token file materialized by litellm-chatgpt-token.service."
      )
      # systemd exports no $HOME for the fixed litellm account
      # either; litellm imports prisma eagerly and Path.home()
      # would abort startup.
      (pkgs.lib.assertMsg
        ((guest.systemd.services.litellm.environment.HOME or null) == guest.services.litellm.stateDir)
        "fabro-vm: the litellm service must export HOME (its DynamicUser unit gets none, and litellm's eager prisma import calls Path.home())."
      )
    ];

  mkLitellmAssertions =
    {
      guest,
      guestPkgs,
      catalog,
    }:
    let
      pgDeclaration = guest.fabro.postgres;
      pgDeclaredRoles = builtins.attrNames pgDeclaration.roles;
      pgDeclaredDatabases = builtins.attrNames pgDeclaration.databases;

      # Rendered LiteLLM database wiring (configurations/fabro-vm/
      # litellm-db.nix): the proxy's database identity, the package with
      # its generated Prisma client, the socket URL, and the
      # provisioning units that must precede the proxy. Each binding
      # falls back to a null/empty value, so a missing element fails the
      # matching assertion with its own message instead of a
      # module-internal error.
      litellm = guest.services.litellm;
      litellmUnit = guest.systemd.services.litellm;
      litellmDbInitUnit = guest.systemd.services.litellm-db-init or { };
      litellmBootstrapUnit = guest.systemd.services.postgres-bootstrap or { };
      litellmGrantsUnit = guest.systemd.services.postgres-grants or { };
      litellmCatalog = catalog;
      litellmDatabaseName = "litellm";
      litellmAppRole = "litellm_app";
      litellmMigratorRole = "litellm_migrator";
      litellmDatabase =
        pgDeclaration.databases.${litellmDatabaseName} or {
          owner = null;
          extensions = [ ];
        };
      litellmUrl = litellm.environment.DATABASE_URL or "";
      litellmUrlUser = builtins.match "postgresql://([^:@/]+)@.*" litellmUrl;
      litellmUrlDatabase = builtins.match "postgresql://[^/]*/([^?]*)\\?.*" litellmUrl;
      litellmExecText = "${toString (litellmUnit.serviceConfig.ExecStart or "")} ${
        toString (litellmUnit.script or "")
      }";
      litellmChatgptRules = builtins.filter (
        rule: builtins.match ".*chatgpt.*" rule != null
      ) guest.systemd.tmpfiles.rules;
      litellmPassthru = litellm.package.passthru or { };
      litellmPrismaClient = litellmPassthru.prismaClient or null;
      litellmRouter = litellm.settings.router_settings or { };
      litellmDecisionDeployments = builtins.filter (
        deployment: (deployment.model_name or "") == "gpt-6-luna-decisions"
      ) (litellm.settings.model_list or [ ]);
      litellmDecisionDeployment =
        if litellmDecisionDeployments == [ ] then { } else builtins.head litellmDecisionDeployments;
      litellmJudgeTokenUnit = guest.systemd.services.litellm-chatgpt-token or { };
      litellmJudgeTokenRefreshUnit = guest.systemd.services.litellm-chatgpt-token-refresh or { };
      litellmJudgeTokenTimer = guest.systemd.timers.litellm-chatgpt-token-refresh or { };
      litellmMissingUnits = builtins.filter (name: !(builtins.hasAttr name guest.systemd.services)) [
        "postgresql-setup"
        "postgres-bootstrap"
        "litellm-db-init"
        "postgres-grants"
      ];
      # Grants compared as "<scope>:<sorted privileges>" so an assertion
      # checks scope and privilege sets instead of declaration order.
      litellmGrantEntries =
        grants:
        builtins.sort builtins.lessThan (
          map (
            grant:
            "${grant.on}:${builtins.concatStringsSep " " (builtins.sort builtins.lessThan grant.privileges)}"
          ) grants
        );
      litellmAppGrantEntries = litellmGrantEntries (
        builtins.filter (
          grant: grant.database == litellmDatabaseName && grant.role == litellmAppRole
        ) pgDeclaration.grants
      );
      litellmMigratorGrantEntries = litellmGrantEntries (
        builtins.filter (
          grant: grant.database == litellmDatabaseName && grant.role == litellmMigratorRole
        ) pgDeclaration.grants
      );
      litellmExpectedAppGrantEntries = [
        "all-sequences:SELECT USAGE"
        "all-tables:DELETE INSERT SELECT UPDATE"
        "database:CONNECT"
        "schema:USAGE"
      ];
    in
    [
      (pkgs.lib.assertMsg (pgDeclaration.databases ? litellm)
        "fabro-vm: fabro.postgres.databases.litellm must be declared (the proxy's state store); declared databases are [ ${pkgs.lib.concatStringsSep ", " pgDeclaredDatabases} ]."
      )
      (pkgs.lib.assertMsg (pgDeclaration.roles ? litellm_app && pgDeclaration.roles ? litellm_migrator)
        "fabro-vm: fabro.postgres.roles must declare both litellm_app (the proxy) and litellm_migrator (schema initialization); declared roles are [ ${pkgs.lib.concatStringsSep ", " pgDeclaredRoles} ]."
      )
      (pkgs.lib.assertMsg
        (litellmDatabase.owner == litellmMigratorRole && litellmDatabase.owner != litellmAppRole)
        "fabro-vm: fabro.postgres.databases.litellm.owner must be the migration role litellm_migrator and not the application role litellm_app (Requirement 5.5: one migration role and one separate application role); got '${toString litellmDatabase.owner}'."
      )
      (pkgs.lib.assertMsg
        (
          pgDeclaration.roles.litellm_app.systemUser == "litellm"
          && pgDeclaration.roles.litellm_migrator.systemUser == "litellm-migrator"
          && pgDeclaration.roles.litellm_app.systemUser != pgDeclaration.roles.litellm_migrator.systemUser
        )
        "fabro-vm: fabro.postgres.roles.litellm_app.systemUser must be litellm and fabro.postgres.roles.litellm_migrator.systemUser must be litellm-migrator, as two distinct fixed accounts (peer authentication maps each to its own role); got '${pgDeclaration.roles.litellm_app.systemUser}' and '${pgDeclaration.roles.litellm_migrator.systemUser}'."
      )
      (pkgs.lib.assertMsg (litellmAppGrantEntries == litellmExpectedAppGrantEntries)
        "fabro-vm: fabro.postgres.grants for litellm_app on database litellm must be exactly [ ${pkgs.lib.concatStringsSep ", " litellmExpectedAppGrantEntries} ]: CONNECT on the database, USAGE on schema public, table DML, sequence USAGE/SELECT, and no DDL privilege; got [ ${pkgs.lib.concatStringsSep ", " litellmAppGrantEntries} ]."
      )
      (pkgs.lib.assertMsg (litellmMigratorGrantEntries == [ ])
        "fabro-vm: fabro.postgres.grants must not target the migration role litellm_migrator on database litellm (it owns the database; the separate application role holds the object grants); got [ ${pkgs.lib.concatStringsSep ", " litellmMigratorGrantEntries} ]."
      )
      (pkgs.lib.assertMsg (pgDeclaration.schemaInitUnits == [ "litellm-db-init.service" ])
        "fabro-vm: fabro.postgres.schemaInitUnits must be [ litellm-db-init.service ] so postgres-grants and the proxy wait for the schema-initialization step; got [ ${pkgs.lib.concatStringsSep ", " pgDeclaration.schemaInitUnits} ]."
      )
      # The proxy package and environment: `litellm-db` carries the
      # client generated from the same schema the init unit pushes,
      # the socket URL names the application role with no credential,
      # and schema updates are disabled because `litellm-db-init`
      # owns `prisma db push`.
      (pkgs.lib.assertMsg
        (
          toString litellm.package == toString guestPkgs.litellm-db-unstable
          && (litellm.package.pname or "") == "litellm"
          && (litellm.package.version or "") == "1.113.2"
        )
        "fabro-vm: services.litellm.package must be pkgs.litellm-db-unstable (LiteLLM 1.113.2 with the generated Prisma client); got '${toString litellm.package}'."
      )
      (pkgs.lib.assertMsg (builtins.length litellmDecisionDeployments == 1)
        "fabro-vm: LiteLLM's model_list must contain exactly one gpt-6-luna-decisions deployment for judge-openai; got ${toString (builtins.length litellmDecisionDeployments)}."
      )
      (pkgs.lib.assertMsg
        (
          (litellmDecisionDeployment.model_info.mode or "") == "evaluation"
          && (litellmDecisionDeployment.litellm_params.model or "") == "openai/gpt-6-luna"
          && (litellmDecisionDeployment.litellm_params.api_key or "") == "os.environ/OPENAI_API_KEY"
        )
        "fabro-vm: the gpt-6-luna-decisions deployment must be an evaluation-mode openai/gpt-6-luna deployment authenticated by os.environ/OPENAI_API_KEY."
      )
      (pkgs.lib.assertMsg
        (
          !(litellmCatalog.openCode.models ? gpt-6-luna-decisions)
          && !(litellmCatalog.fabro.models ? gpt-6-luna-decisions)
        )
        "fabro-vm: gpt-6-luna-decisions is a gateway-only Decisions model and must not appear in the OpenCode or Fabro chat model projections."
      )
      (pkgs.lib.assertMsg
        (
          guest.systemd.services ? litellm-chatgpt-token
          && guest.systemd.services ? litellm-chatgpt-token-refresh
          && guest.systemd.paths ? litellm-chatgpt-token-refresh
          && builtins.elem "paths.target" (guest.systemd.paths.litellm-chatgpt-token-refresh.wantedBy or [ ])
          && builtins.elem "litellm.service" (litellmJudgeTokenUnit.before or [ ])
          && builtins.elem "litellm-chatgpt-token.service" (litellmUnit.wants or [ ])
          && builtins.elem "litellm-chatgpt-token.service" (litellmUnit.after or [ ])
          && builtins.elem "timers.target" (litellmJudgeTokenTimer.wantedBy or [ ])
          && (litellmJudgeTokenRefreshUnit.serviceConfig.Type or "") == "oneshot"
        )
        "fabro-vm: the ChatGPT token helper and its hourly refresh timer must materialize /var/lib/litellm/openai.env before litellm.service starts."
      )
      (pkgs.lib.assertMsg
        (
          litellmPassthru ? prismaClient
          && (litellmPrismaClient.pname or "") == "litellm-prisma-client"
          && (litellmPassthru.prismaVersion or "") == "5.17.0"
        )
        "fabro-vm: services.litellm.package.passthru.prismaClient must be the generated litellm-prisma-client at Prisma 5.17.0 (the proxy imports the client generated from its own schema, never a bare prisma package); got '${
          if litellmPrismaClient == null then "<missing>" else toString litellmPrismaClient
        }' at Prisma '${toString (litellmPassthru.prismaVersion or "<missing>")}'."
      )
      (pkgs.lib.assertMsg
        (builtins.any (
          package: toString package == toString litellm.package
        ) guest.environment.systemPackages)
        "fabro-vm: environment.systemPackages must install the litellm-db proxy package (${toString litellm.package})."
      )
      (pkgs.lib.assertMsg
        (
          pkgs.lib.hasInfix "host=/run/postgresql" litellmUrl
          && litellmUrlUser == [ litellmAppRole ]
          && litellmUrlDatabase == [ litellmDatabaseName ]
        )
        "fabro-vm: services.litellm.environment.DATABASE_URL must connect as litellm_app to database litellm over the Unix socket (host=/run/postgresql, Requirement 6.3); rendered user '${toString litellmUrlUser}', database '${toString litellmUrlDatabase}'."
      )
      (pkgs.lib.assertMsg
        (
          builtins.match "postgresql://[^/@]*:[^/@]*@.*" litellmUrl == null
          && builtins.match ".*password=.*" litellmUrl == null
        )
        "fabro-vm: services.litellm.environment.DATABASE_URL must carry no password in its user-information section and no password parameter (peer authentication needs no credential, Requirement 9.1)."
      )
      (pkgs.lib.assertMsg ((litellm.environment.DISABLE_SCHEMA_UPDATE or "") == "true")
        "fabro-vm: services.litellm.environment.DISABLE_SCHEMA_UPDATE must be \"true\" (the separate litellm-db-init unit owns prisma db push, Requirement 7.11); got '${
          toString (litellm.environment.DISABLE_SCHEMA_UPDATE or "<unset>")
        }'."
      )
      (pkgs.lib.assertMsg
        (
          litellm.environment ? PRISMA_QUERY_ENGINE_BINARY
          && pkgs.lib.hasInfix "litellm-prisma-engines" litellm.environment.PRISMA_QUERY_ENGINE_BINARY
          && pkgs.lib.hasSuffix "/bin/query-engine" litellm.environment.PRISMA_QUERY_ENGINE_BINARY
        )
        "fabro-vm: services.litellm.environment.PRISMA_QUERY_ENGINE_BINARY must be the pinned litellm-prisma-engines query engine (so the proxy never downloads an engine); got '${
          toString (litellm.environment.PRISMA_QUERY_ENGINE_BINARY or "<unset>")
        }'."
      )
      (pkgs.lib.assertMsg
        (builtins.match ".*prisma[[:space:]]+db[[:space:]]+push.*" litellmExecText == null)
        "fabro-vm: systemd.services.litellm must not run prisma db push (litellm-db-init owns schema initialization, Requirement 6.12); got '${litellmExecText}'."
      )
      # The proxy unit: the fixed `litellm` account (peer
      # authentication maps it to litellm_app) and hard dependencies
      # on the schema-initialization and grant units.
      (pkgs.lib.assertMsg
        (
          (litellmUnit.serviceConfig.User or "") == "litellm"
          && (litellmUnit.serviceConfig.Group or "") == "litellm"
        )
        "fabro-vm: systemd.services.litellm must run as the fixed litellm user and group (peer authentication maps that account to litellm_app); got '${
          litellmUnit.serviceConfig.User or "<unset>"
        }':'${litellmUnit.serviceConfig.Group or "<unset>"}'."
      )
      (pkgs.lib.assertMsg (!(litellmUnit.serviceConfig.DynamicUser or false))
        "fabro-vm: systemd.services.litellm.serviceConfig.DynamicUser must be false (a dynamic account cannot peer-authenticate as litellm_app, Requirement 8.9); got 'true'."
      )
      (pkgs.lib.assertMsg ((litellmUnit.serviceConfig.PrivateUsers or false) == false)
        "fabro-vm: systemd.services.litellm.serviceConfig.PrivateUsers must stay false (a user namespace rewrites the socket peer credentials, so the connection could not assume litellm_app); got 'true'."
      )
      (pkgs.lib.assertMsg
        (
          builtins.elem "litellm-db-init.service" (litellmUnit.requires or [ ])
          && builtins.elem "postgres-grants.service" (litellmUnit.requires or [ ])
        )
        "fabro-vm: systemd.services.litellm.requires must contain litellm-db-init.service and postgres-grants.service (Requirement 8.8: the proxy requires the schema-initialization step); got [ ${
          pkgs.lib.concatStringsSep ", " (litellmUnit.requires or [ ])
        } ]."
      )
      (pkgs.lib.assertMsg
        (
          builtins.elem "litellm-db-init.service" (litellmUnit.after or [ ])
          && builtins.elem "postgres-grants.service" (litellmUnit.after or [ ])
        )
        "fabro-vm: systemd.services.litellm.after must contain litellm-db-init.service and postgres-grants.service (Requirement 7.10: the proxy starts only after the schema step); got [ ${
          pkgs.lib.concatStringsSep ", " (litellmUnit.after or [ ])
        } ]."
      )
      # The provisioning chain the design's boot flow declares:
      # postgresql -> postgresql-setup -> postgres-bootstrap ->
      # litellm-db-init -> postgres-grants -> litellm. The two
      # provisioning oneshots run the cluster superuser account and
      # the schema-initialization oneshot its own migration account.
      (pkgs.lib.assertMsg (litellmMissingUnits == [ ])
        "fabro-vm: the provisioning chain must define postgresql-setup, postgres-bootstrap, litellm-db-init, and postgres-grants units; '${builtins.head litellmMissingUnits}' is missing."
      )
      (pkgs.lib.assertMsg
        (
          ((litellmDbInitUnit.serviceConfig or { }).Type or "") == "oneshot"
          && ((litellmDbInitUnit.serviceConfig or { }).RemainAfterExit or false)
          && ((litellmDbInitUnit.serviceConfig or { }).User or "") == "litellm-migrator"
          && ((litellmDbInitUnit.serviceConfig or { }).Group or "") == "litellm-migrator"
        )
        "fabro-vm: systemd.services.litellm-db-init must be a RemainAfterExit oneshot running as the litellm-migrator account (the schema-initialization role's system user); got Type='${
          (litellmDbInitUnit.serviceConfig or { }).Type or "<unset>"
        }' User='${(litellmDbInitUnit.serviceConfig or { }).User or "<unset>"}' Group='${
          (litellmDbInitUnit.serviceConfig or { }).Group or "<unset>"
        }' RemainAfterExit='${
          toString ((litellmDbInitUnit.serviceConfig or { }).RemainAfterExit or false)
        }'."
      )
      (pkgs.lib.assertMsg
        (
          builtins.elem "postgres-bootstrap.service" (litellmDbInitUnit.requires or [ ])
          && builtins.elem "postgres-bootstrap.service" (litellmDbInitUnit.after or [ ])
          && builtins.elem "postgres-grants.service" (litellmDbInitUnit.before or [ ])
          && builtins.elem "multi-user.target" (litellmDbInitUnit.wantedBy or [ ])
        )
        "fabro-vm: systemd.services.litellm-db-init must require and start after postgres-bootstrap.service, run before postgres-grants.service, and be wanted by multi-user.target (the chain is postgresql -> postgresql-setup -> postgres-bootstrap -> litellm-db-init -> postgres-grants -> litellm); got requires=[ ${
          pkgs.lib.concatStringsSep ", " (litellmDbInitUnit.requires or [ ])
        } ] before=[ ${pkgs.lib.concatStringsSep ", " (litellmDbInitUnit.before or [ ])} ]."
      )
      (pkgs.lib.assertMsg
        (
          ((litellmBootstrapUnit.serviceConfig or { }).Type or "") == "oneshot"
          && ((litellmBootstrapUnit.serviceConfig or { }).RemainAfterExit or false)
          && ((litellmBootstrapUnit.serviceConfig or { }).User or "") == "postgres"
          && builtins.elem "postgresql.service" (litellmBootstrapUnit.requires or [ ])
          && builtins.elem "postgresql-setup.service" (litellmBootstrapUnit.requires or [ ])
          && builtins.elem "postgresql.service" (litellmBootstrapUnit.after or [ ])
          && builtins.elem "postgresql-setup.service" (litellmBootstrapUnit.after or [ ])
          && builtins.elem "litellm-db-init.service" (litellmBootstrapUnit.before or [ ])
        )
        "fabro-vm: systemd.services.postgres-bootstrap must be a RemainAfterExit oneshot running as postgres after postgresql.service and postgresql-setup.service and before litellm-db-init.service; got User='${
          (litellmBootstrapUnit.serviceConfig or { }).User or "<unset>"
        }' requires=[ ${pkgs.lib.concatStringsSep ", " (litellmBootstrapUnit.requires or [ ])} ] after=[ ${
          pkgs.lib.concatStringsSep ", " (litellmBootstrapUnit.after or [ ])
        } ] before=[ ${pkgs.lib.concatStringsSep ", " (litellmBootstrapUnit.before or [ ])} ]."
      )
      (pkgs.lib.assertMsg
        (
          ((litellmGrantsUnit.serviceConfig or { }).Type or "") == "oneshot"
          && ((litellmGrantsUnit.serviceConfig or { }).RemainAfterExit or false)
          && ((litellmGrantsUnit.serviceConfig or { }).User or "") == "postgres"
          && builtins.elem "postgres-bootstrap.service" (litellmGrantsUnit.requires or [ ])
          && builtins.elem "postgres-bootstrap.service" (litellmGrantsUnit.after or [ ])
          && builtins.elem "litellm-db-init.service" (litellmGrantsUnit.requires or [ ])
          && builtins.elem "litellm-db-init.service" (litellmGrantsUnit.after or [ ])
        )
        "fabro-vm: systemd.services.postgres-grants must be a RemainAfterExit oneshot running as postgres after postgres-bootstrap.service and every fabro.postgres.schemaInitUnits entry (litellm-db-init.service); got User='${
          (litellmGrantsUnit.serviceConfig or { }).User or "<unset>"
        }' requires=[ ${pkgs.lib.concatStringsSep ", " (litellmGrantsUnit.requires or [ ])} ] after=[ ${
          pkgs.lib.concatStringsSep ", " (litellmGrantsUnit.after or [ ])
        } ]."
      )
      # The fixed account must inherit the existing ChatGPT
      # credential: the state directory keeps its path and the
      # tmpfiles rules re-own the `chatgpt` subdirectory (Requirement
      # 6.11).
      (pkgs.lib.assertMsg
        (
          litellm.stateDir == "/var/lib/litellm"
          && (litellm.environment.CHATGPT_TOKEN_DIR or "") == "/var/lib/litellm/chatgpt"
        )
        "fabro-vm: services.litellm.stateDir must stay /var/lib/litellm with CHATGPT_TOKEN_DIR=/var/lib/litellm/chatgpt so the fixed account reuses the existing ChatGPT credential (Requirement 6.11); got '${litellm.stateDir}' and '${
          toString (litellm.environment.CHATGPT_TOKEN_DIR or "<unset>")
        }'."
      )
      (pkgs.lib.assertMsg
        (
          litellmChatgptRules == [
            "d /var/lib/litellm/chatgpt 0700 litellm litellm - -"
            "Z /var/lib/litellm/chatgpt 0700 litellm litellm - -"
          ]
        )
        "fabro-vm: systemd.tmpfiles.rules must create and recursively re-own /var/lib/litellm/chatgpt 0700 to the fixed litellm user (the credential directory predates the dynamic-account removal); got [ ${pkgs.lib.concatStringsSep " | " litellmChatgptRules} ]."
      )
      # The proxy's placement and failover policy is part of the
      # unchanged proxy contract (Requirement 6.9); `max_fallbacks`
      # stays bounded by the catalog's largest logical-model group.
      (pkgs.lib.assertMsg
        (
          (litellmRouter.routing_strategy or "") == "simple-shuffle"
          && (litellmRouter.optional_pre_call_checks or [ ]) == [ "session_affinity" ]
          && (litellmRouter.deployment_affinity_ttl_seconds or null) == 21600
          && (litellmRouter.num_retries or null) == 0
          && (litellmRouter.enable_weighted_failover or false)
          && (litellmRouter.allowed_fails or null) == 0
          && (litellmRouter.cooldown_time or null) == 60
          && (litellmRouter.max_fallbacks or null) == (litellmCatalog.maxGroupSize - 1)
          && !(litellmRouter ? fallbacks)
          && !(litellmRouter ? context_window_fallbacks)
          && !(litellmRouter ? model_group_alias)
        )
        "fabro-vm: services.litellm.settings.router_settings must keep the pinned placement and failover policy (routing_strategy=simple-shuffle, session_affinity at 21600s, num_retries=0, weighted failover, allowed_fails=0, cooldown 60s, max_fallbacks=${
          toString (litellmCatalog.maxGroupSize - 1)
        }, and no cross-model fallback or alias); got ${builtins.toJSON litellmRouter}."
      )
      (pkgs.lib.assertMsg (builtins.hasAttr "opencode-api-key" guest.sops.secrets) "fabro-vm: sops.secrets must declare the opencode provider key.")
      (pkgs.lib.assertMsg (
        pkgs.lib.hasInfix ("OPENCODE_API_KEY" + "=") guest.sops.templates."litellm-env".content
        &&
          pkgs.lib.hasInfix guest.sops.placeholder."opencode-api-key"
            guest.sops.templates."litellm-env".content
      ) "fabro-vm: the litellm env template must export OPENCODE_API_KEY from the sops store.")
      (pkgs.lib.assertMsg
        (
          let
            catalog = litellmCatalog;
            models = guest.services.litellm.settings.model_list;
            forwarding =
              guest.services.litellm.settings.litellm_settings.model_group_settings.forward_client_headers_to_llm_api;
            ids = map (m: m.model_info.id) models;
            badName = pkgs.lib.findFirst (m: builtins.match "[^/]+" m.model_name == null) null models;
            badShape = pkgs.lib.findFirst (
              m: builtins.match "[^/@]+@[^/@]+" m.model_info.id == null
            ) null models;
            duplicateId =
              (pkgs.lib.foldl'
                (
                  state: id:
                  if state.found != null then
                    state
                  else if builtins.elem id state.seen then
                    state // { found = id; }
                  else
                    state // { seen = state.seen ++ [ id ]; }
                )
                {
                  seen = [ ];
                  found = null;
                }
                ids
              ).found;
            badWeight = pkgs.lib.findFirst (m: !(builtins.isInt (m.litellm_params.weight or null))) null models;
            badOrder = pkgs.lib.findFirst (
              m: !(builtins.isInt (m.litellm_params.order or null)) || (m.litellm_params.order or 0) < 1
            ) null models;
            expectedById = builtins.listToAttrs (
              map (m: {
                name = m.model_info.id;
                value = m;
              }) catalog.modelList
            );
            actualById = builtins.listToAttrs (
              map (m: {
                name = m.model_info.id;
                value = m;
              }) models
            );
            missing = builtins.filter (id: !(builtins.hasAttr id actualById)) (builtins.attrNames expectedById);
            extra = builtins.filter (id: !(builtins.hasAttr id expectedById)) (builtins.attrNames actualById);
            mismatch = pkgs.lib.findFirst (id: actualById.${id} != expectedById.${id}) null (
              builtins.attrNames expectedById
            );
          in
          if badName != null then
            throw "fabro-vm: litellm model_list contains a provider-scoped model_name '${badName.model_name}'"
          else if badShape != null then
            throw "fabro-vm: litellm deployment id '${badShape.model_info.id}' must have the form <logical>@<provider>"
          else if duplicateId != null then
            throw "fabro-vm: litellm deployment id '${duplicateId}' is not unique"
          else if badWeight != null then
            throw "fabro-vm: litellm model '${badWeight.model_name}' must carry an integer weight"
          else if badOrder != null then
            throw "fabro-vm: litellm model '${badOrder.model_name}' must carry an integer order of at least 1"
          else if missing != [ ] then
            throw "fabro-vm: litellm model_list is missing '${builtins.head missing}'"
          else if extra != [ ] then
            throw "fabro-vm: litellm model_list serves unknown deployment '${builtins.head extra}'"
          else if mismatch != null then
            throw "fabro-vm: litellm deployment '${mismatch}' disagrees with the catalog"
          else if forwarding != catalog.forwardClientHeaders then
            throw "fabro-vm: litellm forwarding list must equal the catalog projection; got ${builtins.toJSON forwarding}"
          else
            true
        )
        "fabro-vm: litellm model_list must serve every catalog deployment under a provider-free model_name with a unique <logical>@<provider> id, an integer weight, and an integer order of at least 1, and must forward client headers exactly for the catalog's OpenCode-served groups; iceman-contributor-free must stay absent."
      )
    ];
}
