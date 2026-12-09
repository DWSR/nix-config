# The fixed system accounts and database declarations for the LiteLLM
# database wiring.
#
# `litellm` runs the proxy and `litellm-migrator` runs the schema
# initialization; peer authentication over the Unix socket maps each account
# to its own database role with no stored credential. Both are plain system
# accounts in their matching groups: no DynamicUser, no privileged
# supplementary group, and no workload unit on the `postgres` account.
#
# The `litellm` database is declared through the shared `fabro.postgres`
# interface only. The migration role owns the database and every object the
# schema-initialization step creates; the separate application role receives
# CONNECT, `public` schema USAGE, and the table/sequence DML the proxy needs,
# with no CREATE anywhere and no cluster-admin attribute. The interface cannot
# express a password, SUPERUSER, CREATEDB, or CREATEROLE.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # The cluster's own client: `psql` and the server must come from the same
  # package so the script never talks to 18.7 through an older client.
  postgresql = config.services.postgresql.finalPackage;

  # LiteLLM's pinned proxy schema: the generated Prisma client and this init
  # step both read it from the same `litellm-db-unstable` closure.
  schemaPath = pkgs.litellm-db-unstable.passthru.schemaPath;

  viewsFile = ./postgres/litellm-views.sql;

  # The schema-initialization step, shared by the systemd unit and the
  # `litellm-db-init` repository check. `db push` applies the pinned schema as
  # the migration role without generating a client. Prisma classifies a new
  # unique constraint as a data-loss warning even though it only adds an
  # index: the database rejects the constraint if duplicate rows exist, so no
  # row can be dropped. When every blocked change is one of those additions,
  # the script retries once with `--accept-data-loss`; any other warning --
  # dropping a table, column, constraint, or enum value, or a lossy type
  # change -- still fails and prints the diff. The cluster's own `psql` then
  # creates or refreshes the eight proxy views; `ON_ERROR_STOP=1` makes a
  # failing statement fail the unit and print the offending SQL. `--help`
  # names both inputs for the check and an operator.
  litellmDbInit = pkgs.writeShellApplication {
    name = "litellm-db-init";
    runtimeInputs = [ pkgs.coreutils ];
    text = ''
      usage() {
        cat <<'EOF'
      Usage: litellm-db-init [--help]

      Apply LiteLLM's pinned Prisma schema to the `litellm` database as
      `litellm_migrator`, then re-apply the proxy's eight views.

      Schema: ${schemaPath}
      Views:  ${viewsFile}
      EOF
      }

      # The only data-loss warning the retry accepts is a unique-constraint
      # addition. Requiring every bullet to match this exactly keeps a
      # destructive change in the same diff from being accepted with it. The
      # backticks in the pattern are Prisma's literal warning text, not shell
      # substitution.
      # shellcheck disable=SC2016
      only_adds_unique_constraints() {
        local log="$1"
        local found=0
        local line
        while IFS= read -r line || [ -n "$line" ]; do
          line="''${line%$'\r'}"
          case "$line" in
            *'• '*)
              found=1
              line="''${line#*• }"
              case "$line" in
                'A unique constraint covering the columns `'*'` on the table `'*'` will be added. If there are existing duplicate values, this will fail.')
                  ;;
                *)
                  return 1
                  ;;
              esac
              ;;
          esac
        done < "$log"
        [ "$found" -eq 1 ]
      }

      prisma_push() {
        ${pkgs.litellm-prisma-cli-unstable}/bin/prisma db push --skip-generate --schema ${schemaPath} "$@"
      }

      if [ "''${1:-}" = "--help" ] || [ "''${1:-}" = "-h" ]; then
        usage
        exit 0
      fi
      if [ "''${#}" -ne 0 ]; then
        usage >&2
        exit 2
      fi

      push_log="$(mktemp)"
      trap 'rm -f "$push_log"' EXIT

      echo "litellm-db-init: applying LiteLLM's Prisma schema"
      if prisma_push >"$push_log" 2>&1; then
        cat "$push_log"
      else
        status=$?
        cat "$push_log" >&2
        if only_adds_unique_constraints "$push_log"; then
          echo "litellm-db-init: the schema only adds unique constraints; retrying with --accept-data-loss (duplicate rows still fail the constraint)" >&2
          prisma_push --accept-data-loss
        else
          echo "litellm-db-init: not retrying with --accept-data-loss: the failure above is not limited to additive unique constraints" >&2
          exit "$status"
        fi
      fi

      echo "litellm-db-init: applying the LiteLLM views"
      ${postgresql}/bin/psql -v ON_ERROR_STOP=1 -f ${viewsFile}
    '';
  };
in
{
  fabro.postgres = {
    databases.litellm.owner = "litellm_migrator";

    roles = {
      litellm_migrator.systemUser = "litellm-migrator";
      litellm_app.systemUser = "litellm";
    };

    # The application role's minimum proxy footprint: CONNECT on the database,
    # USAGE on schema `public`, read/write on every migration-created table and
    # view, and USAGE/SELECT on its sequences. The bootstrap and grant units
    # also revoke CREATE on the database and `public`, so the application role
    # cannot create, alter, or drop a persistent object.
    grants = [
      {
        database = "litellm";
        role = "litellm_app";
        privileges = [ "CONNECT" ];
        on = "database";
      }
      {
        database = "litellm";
        role = "litellm_app";
        privileges = [ "USAGE" ];
        on = "schema";
      }
      {
        database = "litellm";
        role = "litellm_app";
        privileges = [
          "SELECT"
          "INSERT"
          "UPDATE"
          "DELETE"
        ];
        on = "all-tables";
      }
      {
        database = "litellm";
        role = "litellm_app";
        privileges = [
          "USAGE"
          "SELECT"
        ];
        on = "all-sequences";
      }
    ];

    # `postgres-grants` runs after this unit, so the proxy receives the table
    # and sequence grants only once the migration role has created the schema.
    schemaInitUnits = [ "litellm-db-init.service" ];
  };

  users.groups.litellm = { };
  users.groups.litellm-migrator = { };

  users.users.litellm = {
    isSystemUser = true;
    group = "litellm";
    description = "LiteLLM proxy service account";
  };

  users.users.litellm-migrator = {
    isSystemUser = true;
    group = "litellm-migrator";
    description = "LiteLLM schema-initialization service account";
  };

  # The rest of the state directory is owned by the nixpkgs module's
  # `StateDirectory`; the OAuth credential directory predates the fixed
  # account (the previous dynamic user owned it), so create it and
  # recursively re-own the existing tree to the fixed `litellm` user. The
  # rules only set ownership/mode: no credential value is read or written.
  systemd.tmpfiles.rules = [
    # The boot-time ChatGPT token helper runs before litellm.service and
    # writes into the state dir, so create the parent here (owned by the
    # fixed proxy account).
    "d ${config.services.litellm.stateDir} 0755 litellm litellm - -"
    "Z ${config.services.litellm.stateDir} 0755 litellm litellm - -"
    "d ${config.services.litellm.stateDir}/chatgpt 0700 litellm litellm - -"
    "Z ${config.services.litellm.stateDir}/chatgpt 0700 litellm litellm - -"
  ];

  # Install the script as well as running it from the unit: `litellm-db-init`
  # stays importable by the `litellm-db-init` repository check (and runnable by
  # an operator), and the unit and the check execute the same store path.
  environment.systemPackages = [ litellmDbInit ];

  # The schema-initialization oneshot runs as the migration account after the
  # bootstrap unit has created the `litellm` database and both roles, and
  # before every unit that consumes the schema (the grant unit and the proxy).
  # It is a oneshot with `RemainAfterExit`, so a switch re-runs it only when
  # its configuration or dependencies change, and a failed Prisma or `psql`
  # invocation leaves the unit failed with the output in the journal. The
  # environment mirrors the design's unit matrix: Prisma connects through the
  # socket URL, `psql` through the `PG*` variables, and both use the pinned
  # engines from `litellm-prisma-engines` (never a download or a client
  # generation at run time).
  systemd.services.litellm-db-init = {
    description = "Initialize the LiteLLM database schema and views";
    wantedBy = [ "multi-user.target" ];
    requires = [ "postgres-bootstrap.service" ];
    after = [ "postgres-bootstrap.service" ];
    before = [ "postgres-grants.service" ];

    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      User = "litellm-migrator";
      Group = "litellm-migrator";
      ExecStart = lib.getExe litellmDbInit;
    };

    environment = {
      DATABASE_URL = "postgresql://litellm_migrator@localhost/litellm?host=/run/postgresql";
      PGHOST = "/run/postgresql";
      PGPORT = toString config.services.postgresql.settings.port;
      PGUSER = "litellm_migrator";
      PGDATABASE = "litellm";
      HOME = "/tmp";
      CHECKPOINT_DISABLE = "1";
      PRISMA_HIDE_UPDATE_MESSAGE = "1";
      PRISMA_SCHEMA_ENGINE_BINARY = "${pkgs.litellm-prisma-engines-unstable}/bin/schema-engine";
      PRISMA_QUERY_ENGINE_BINARY = "${pkgs.litellm-prisma-engines-unstable}/bin/query-engine";
      PRISMA_CLI_QUERY_ENGINE_TYPE = "binary";
    };
  };

  # The proxy runs as the fixed `litellm` account against the socket database.
  # It connects as `litellm_app` with peer authentication, so no password
  # appears in its environment or unit: the socket `host` parameter names the
  # cluster directory explicitly, and `PrivateUsers` must stay off or the peer
  # credentials would carry the namespace's UID instead of `litellm`. Schema
  # updates are disabled because the separate `litellm-db-init` unit owns
  # `prisma db push`; the proxy starts only after that unit and the grant unit
  # have succeeded, and only after the cluster itself is up.
  systemd.services.litellm = {
    requires = [
      "litellm-db-init.service"
      "postgres-grants.service"
      "postgresql.service"
      "postgresql-setup.service"
    ];
    after = [
      "litellm-db-init.service"
      "postgres-grants.service"
      "postgresql.service"
      "postgresql-setup.service"
    ];

    # prisma-client-py shells out to `openssl version -v` on every connect to
    # pick its query-engine target, even though the binary is already pinned;
    # without it the proxy cannot reach the database.
    path = lib.mkBefore [ pkgs.openssl ];

    serviceConfig = {
      User = "litellm";
      Group = "litellm";
      DynamicUser = lib.mkForce false;
      PrivateUsers = lib.mkForce false;
    };
  };

  services.litellm = {
    package = pkgs.litellm-db-unstable;

    environment = {
      DATABASE_URL = "postgresql://litellm_app@localhost/litellm?host=/run/postgresql";
      DISABLE_SCHEMA_UPDATE = "true";
      PRISMA_QUERY_ENGINE_BINARY = "${pkgs.litellm-prisma-engines-unstable}/bin/query-engine";
    };
  };
}
