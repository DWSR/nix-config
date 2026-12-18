# Home Manager module for the upstream Pi coding agent.
#
# The official `earendil-works/pi` flake publishes the `pi` package only, so
# this area owns the `programs.pi.coding-agent` wrapper that
# `modules/pi.nix` configures. The option surface matches the wrapper this
# repo previously took from the third-party `lukasl-dev/pi.nix` flake, trimmed
# to the options the repo sets (no jail, models.json, mcp.json, prompt
# templates, or free-form extra arguments).
{
  config,
  lib,
  pkgs,
  piFlake,
  nonoFlake,
  ...
}:
let
  cfg = config.programs.pi.coding-agent;

  rulesPath =
    if cfg.rules == null then
      null
    else if builtins.isPath cfg.rules then
      cfg.rules
    else
      pkgs.writeText "pi-AGENTS.md" cfg.rules;

  pathFlags =
    flag: paths:
    lib.concatMap (path: [
      flag
      "${path}"
    ]) paths;

  resourceArgs =
    lib.optionals (rulesPath != null) [
      "--append-system-prompt"
      "${rulesPath}"
    ]
    ++ pathFlags "--skill" cfg.skills
    ++ pathFlags "--extension" cfg.extensions
    ++ pathFlags "--theme" cfg.themes;

  settingsPath =
    if cfg.settings == { } then
      null
    else
      pkgs.writeText "pi-settings.json" (builtins.toJSON cfg.settings);

  envPrelude = lib.optionalString (cfg.environment != null) (
    lib.concatLines (
      lib.mapAttrsToList (
        name: value:
        if value ? file then
          "export ${lib.escapeShellArg name}=\"$(cat ${lib.escapeShellArg "${value.file}"})\""
        else
          "export ${lib.escapeShellArg name}=${lib.escapeShellArg value.value}"
      ) cfg.environment
    )
  );

  # Merged on every invocation so `/settings` writes and unmanaged keys survive
  # while the declared values still win.
  settingsPrelude = lib.optionalString (settingsPath != null) ''
    PI_CODING_AGENT_DIR="''${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}"
    config_file="$PI_CODING_AGENT_DIR/settings.json"

    if [ -L "$config_file" ]; then
      rm "$config_file"
    fi

    mkdir -p "$PI_CODING_AGENT_DIR"
    tmp="$(mktemp "$PI_CODING_AGENT_DIR/settings.json.XXXXXX")"

    if [ -f "$config_file" ]; then
      ${lib.getExe pkgs.jq} -s '.[0] * .[1]' "$config_file" ${lib.escapeShellArg "${settingsPath}"} > "$tmp"
    else
      printf '%s\n' '{}' | ${lib.getExe pkgs.jq} -s '.[0] * .[1]' - ${lib.escapeShellArg "${settingsPath}"} > "$tmp"
    fi

    chmod 0600 "$tmp"

    if [ ! -f "$config_file" ] || ! cmp -s "$tmp" "$config_file"; then
      mv "$tmp" "$config_file"
    else
      rm "$tmp"
    fi
  '';

  piExecutable = lib.getExe cfg.package;
  nonoPackage = nonoFlake.packages.${pkgs.stdenv.hostPlatform.system}.nono;
  nonoProfile = nonoFlake.profiles.${pkgs.stdenv.hostPlatform.system}.pi-oauth;

  wrapperScript = ''
    ${envPrelude}
    ${settingsPrelude}

    case "''${PI_NONO:-}" in
      "" | 0 | disabled | false | no | off)
        nonoPrefix=()
        ;;
      *)
        nonoPrefix=(${lib.escapeShellArg (lib.getExe nonoPackage)} run --profile ${lib.escapeShellArg nonoProfile} --allow-cwd --)
        ;;
    esac

    case "''${1-}" in
      install | remove | uninstall | update | list | config | auth | mcp)
        exec "''${nonoPrefix[@]}" ${lib.escapeShellArg piExecutable} "$@"
        ;;
      *)
        exec "''${nonoPrefix[@]}" ${lib.escapeShellArg piExecutable} ${
          lib.concatMapStringsSep " " lib.escapeShellArg resourceArgs
        } "$@"
        ;;
    esac
  '';

  wrapped = pkgs.writeShellScriptBin "pi" wrapperScript;

  environmentValue = lib.types.attrTag {
    file = lib.mkOption {
      type = lib.types.either lib.types.str lib.types.path;
      description = "File whose contents are exported at runtime.";
    };
    value = lib.mkOption {
      type = lib.types.str;
      description = "Literal value to export.";
    };
  };

  environmentAttrs = lib.types.addCheck (lib.types.submodule {
    freeformType = lib.types.attrsOf environmentValue;
  }) (values: lib.all lib.isValidPosixName (builtins.attrNames values));
in
{
  options.programs.pi.coding-agent = {
    enable = lib.mkEnableOption "the Pi coding agent";

    package = lib.mkOption {
      type = lib.types.package;
      default = piFlake.packages.${pkgs.stdenv.hostPlatform.system}.pi;
      defaultText = lib.literalExpression "pi.packages.\${system}.pi";
      description = "The upstream Pi package to wrap and install.";
    };

    rules = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.either lib.types.lines (lib.types.addCheck lib.types.path builtins.isPath)
      );
      default = null;
      description = ''
        Extra instructions appended to the system prompt via
        `--append-system-prompt`. Inline text or a Nix path.
      '';
      example = lib.literalExpression "./AGENTS.md";
    };

    environment = lib.mkOption {
      type = lib.types.nullOr environmentAttrs;
      default = null;
      description = ''
        Shell environment exported before launching Pi. `{ value = string; }`
        exports a literal value, `{ file = path; }` reads the file at runtime.
      '';
      example = lib.literalExpression ''
        {
          PI_CODING_AGENT_DIR.value = "''${config.home.homeDirectory}/.pi/agent";
          AGENTMEMORY_SECRET.file = config.sops.secrets.agentmemory.path;
        }
      '';
    };

    settings = lib.mkOption {
      type = lib.types.attrs;
      default = { };
      description = ''
        Contents of `settings.json` in Pi's agent configuration directory,
        merged into the existing file on each invocation.
      '';
    };

    extensions = lib.mkOption {
      type = lib.types.listOf (lib.types.either lib.types.path lib.types.str);
      default = [ ];
      description = "Extension paths passed as repeated `--extension` flags.";
    };

    skills = lib.mkOption {
      type = lib.types.listOf lib.types.path;
      default = [ ];
      description = "Skill paths passed as repeated `--skill` flags.";
    };

    themes = lib.mkOption {
      type = lib.types.listOf lib.types.path;
      default = [ ];
      description = "Theme paths passed as repeated `--theme` flags.";
    };

    finalRules = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      internal = true;
      readOnly = true;
    };

    finalArgs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      internal = true;
      readOnly = true;
    };

    finalPackage = lib.mkOption {
      type = lib.types.package;
      internal = true;
      readOnly = true;
    };

    finalScript = lib.mkOption {
      type = lib.types.str;
      internal = true;
      readOnly = true;
    };
  };

  config = lib.mkMerge [
    {
      programs.pi.coding-agent = {
        finalRules = rulesPath;
        finalArgs = resourceArgs;
        finalPackage = wrapped;
        finalScript = wrapperScript;
      };
    }
    (lib.mkIf cfg.enable {
      home.packages = [ cfg.finalPackage ];
    })
  ];
}
