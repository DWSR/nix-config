# Reusable launcher/validator fixtures for the opencode-nono suites. The area
# check and the root real-host check both supply these paths so the Node tests
# never start a nested evaluator inside the build sandbox.
{ pkgs }:
let
  inherit (pkgs) lib;

  basePackage = pkgs.writeShellScriptBin "opencode" ''
    printf "OPENCODE eff=%s prof=%s reason=%s tag=%s args=%s\n" \
      "''${OPENCODE_NONO_EFFECTIVE}" "''${OPENCODE_NONO_PROFILE_EFFECTIVE}" \
      "''${OPENCODE_NONO_DISABLE_REASON}" "''${OPENCODE_NONO_USAGE_TAG}" "''${*}"
  '';

  nonoStub =
    grantJson:
    pkgs.writeShellScriptBin "nono" ''
      if [ "''${1}" = "profile" ] && [ "''${2}" = "show" ]; then
        printf '%s\n' '${grantJson}'
        exit 0
      fi
      if [ "''${1}" = "run" ]; then
        printf "NONO args=%s no-save-prompt=%s\n" "''${*}" "''${NONO_NO_SAVE_PROMPT:-}"
        exit 0
      fi
      printf "NONO unexpected args=%s\n" "''${*}" >&2
      exit 2
    '';

  okGrant = builtins.toJSON {
    network = {
      block = false;
      open_port = [ 8080 ];
      allow_domain = [ ];
    };
  };
  missingGrant = builtins.toJSON {
    network = {
      block = false;
      open_port = [ ];
      allow_domain = [ ];
    };
  };

  mkLauncher =
    {
      defaultState,
      nono,
    }:
    pkgs.callPackage ../scripts/opencode-nono-launcher.nix {
      inherit
        basePackage
        nono
        defaultState
        ;
      preflightScript = "true";
      lspPath = "/dummy/lsp/bin";
    };

  launchers = {
    okComplete = mkLauncher {
      defaultState = "disabled";
      nono = nonoStub okGrant;
    };
    defaultAudit = mkLauncher {
      defaultState = "audit";
      nono = nonoStub okGrant;
    };
    defaultEnforced = mkLauncher {
      defaultState = "enforced";
      nono = nonoStub okGrant;
    };
    noNono = mkLauncher {
      defaultState = "disabled";
      nono = pkgs.runCommand "no-nono" { } "mkdir -p $out";
    };
    grantMissing = mkLauncher {
      defaultState = "enforced";
      nono = nonoStub missingGrant;
    };
  };

  validate = pkgs.callPackage ../scripts/opencode-nono-validate.nix { };

  realLauncher = mkLauncher {
    defaultState = "disabled";
    inherit (pkgs) nono;
  };
in
{
  inherit launchers validate;
  launchersJson = pkgs.writeText "opencode-nono-launchers.json" (
    builtins.toJSON (lib.mapAttrs (_: launcher: "${launcher}/bin/opencode") launchers)
  );
  validateBin = "${validate}/bin/opencode-nono-validate";
  realLauncherBin = "${realLauncher}/bin/opencode";
}
