# Shared contract assertions for the Fly named-app generator.
#
# Both the root public consumer fixture (tests/fly-app/fixture) and this
# area's small consumer evaluate the same function. Each supplies the
# generator, module, image helper, and deploy package from its own locked
# graph; the assertions themselves stay identical.
{
  lib,
  pkgs,
  deployPkgs ? pkgs,
  mkFlyApps,
  flyAppModule,
  mkFlyAppImage,
  deployPackage,
  appModules,
  expected,
  stubDeployProgram,
  moduleName ? "fly-module-fixture",
  name ? "fly-app-generator",
}:
let
  mkApps =
    deployProgram: modules:
    mkFlyApps {
      inherit lib pkgs deployPkgs;
      appModules = modules;
      inherit deployProgram;
    };

  apps = mkApps deployPackage appModules;
  stubApps = mkApps stubDeployProgram appModules;

  collisionResult = builtins.tryEval (
    builtins.deepSeq (builtins.attrNames (
      mkApps stubDeployProgram {
        alpha.flyApp.name = "same-target";
        beta.flyApp.name = "same-target";
      }
    )) true
  );

  invalidNameResult = builtins.tryEval (
    builtins.deepSeq (builtins.attrNames (
      mkApps stubDeployProgram {
        "bad/name".flyApp.name = "bad-name";
      }
    )) true
  );

  moduleApp =
    (lib.evalModules {
      modules = [
        flyAppModule
        { flyApp.name = moduleName; }
      ];
      specialArgs = { inherit pkgs; };
    }).config.flyApp;

  expectedAttributes = map (app: app.attr) expected;
  realPrograms = map (app: apps.${app.attr}.program) expected;
  expectedJson = pkgs.writeText "${name}-expected.json" (builtins.toJSON expected);

  appChecks = lib.concatMapStringsSep "\n" (
    app:
    let
      program = lib.escapeShellArg apps.${app.attr}.program;
      stub = lib.escapeShellArg stubApps.${app.attr}.program;
    in
    ''
      stub_target=$(${stub})
      test "$stub_target" = ${lib.escapeShellArg app.name}

      program=${program}
      if grep -Eq '(^|[[:space:]])(ssh|nixos-rebuild|nixos-enter)([[:space:]]|$)' "$program"; then
        echo "generated app must not use SSH or NixOS activation: $program" >&2
        exit 1
      fi

      spec=$(sed -n 's/^exec .*--spec "\([^"]*\)"$/\1/p' "$program")
      test -n "$spec"
      printf '%s\n' "$spec" >> specs

      deploy_status=0
      if env -u FLY_API_TOKEN "$program" >deploy.stdout 2>deploy.stderr; then
        deploy_status=0
      else
        deploy_status=$?
      fi
      test "$deploy_status" -eq 1
      grep -q "FLY_API_TOKEN is required" deploy.stderr
    ''
  ) expected;
in
assert lib.assertMsg (builtins.isFunction mkFlyApps)
  "fly-app generator must expose mkFlyApps as a function.";
assert lib.assertMsg (builtins.isFunction mkFlyAppImage) "fly-app image helper must be a function.";
assert lib.assertMsg (builtins.isAttrs deployPackage)
  "fly-app deploy runtime must be an attribute set.";
assert lib.assertMsg (
  builtins.attrNames apps == expectedAttributes
) "fly-app generator must expose one deploy-<app> output per declared app name.";
assert lib.assertMsg (
  builtins.length (lib.unique realPrograms) == builtins.length expected
) "each generated fly-app output must carry its own program.";
assert lib.assertMsg (lib.all (
  app: apps.${app.attr}.type == "app"
) expected) "each generated fly-app output must have flake app type.";
assert lib.assertMsg (
  !collisionResult.success
) "two app names targeting the same Fly app must fail evaluation.";
assert lib.assertMsg (
  !invalidNameResult.success
) "an app name that is not usable as a flake attribute must fail evaluation.";
assert lib.assertMsg (
  moduleApp.name == moduleName
) "the Fly app module must evaluate a named declaration.";
pkgs.runCommand name { } ''
  ${appChecks}

  ${pkgs.python3}/bin/python3 - ${expectedJson} specs <<'PY'
  import json
  import os
  import sys

  with open(sys.argv[1], encoding="utf-8") as handle:
      expected = json.load(handle)
  with open(sys.argv[2], encoding="utf-8") as handle:
      specs = [json.load(open(line.strip(), encoding="utf-8")) for line in handle if line.strip()]

  assert len(specs) == len(expected), (specs, expected)
  assert len({json.dumps(spec, sort_keys=True) for spec in specs}) == len(specs), specs
  for spec, wanted in zip(specs, expected):
      assert spec["name"] == wanted["name"], (spec, wanted)
      for key, value in wanted["settings"].items():
          assert spec["settings"][key] == value, (spec, wanted)
      if "sops" in wanted:
          assert spec.get("sops") == wanted["sops"], (spec, wanted)
          assert set(spec["sops"]) == {"defaultSopsFile", "secrets"}, spec
          assert os.path.isabs(spec["sops"]["defaultSopsFile"]), spec
          assert os.path.isfile(spec["sops"]["defaultSopsFile"]), spec
      else:
          assert "sops" not in spec, (spec, wanted)
  PY

  touch "$out"
''
