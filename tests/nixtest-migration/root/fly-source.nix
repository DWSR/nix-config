# Root-owned Fly source-input contract Nixtest cases (spec
# nixtest-root-contracts, task 2.16; Requirements 1.1-1.4, 2.1, 2.4,
# 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subjects are the actual `tests/fly-app/deploy.test.js` source, the
# actual consumer fixture and root lock files, and the actual
# `flake/outputs.nix` composition. The cases assert the declared stub input
# contract, the fixture/root pin identity, and the explicitly supplied script
# inputs. Loopback deployment, credential handling, publication, reconciliation,
# stub deploy execution, and Fly runtime behavior stay in the native Linux
# runtime lane (`checks.aarch64-linux.fly-app-deploy` and the `fly-shell` CI
# lane); this check never evaluates a deployment script, starts a loopback
# server, builds a package, or reads a secret value.
{
  lib,
  src,
  nixpkgsRev,
  nixpkgsNarHash,
  ...
}:
let
  beforeMarker =
    marker: text:
    let
      parts = lib.splitString marker text;
    in
    if builtins.length parts < 2 then "" else builtins.head parts;

  afterMarker =
    marker: text:
    let
      parts = lib.splitString marker text;
    in
    if builtins.length parts < 2 then "" else builtins.elemAt parts 1;

  contains = needle: haystack: lib.hasInfix needle haystack;

  lineMatches =
    pattern: text: lib.any (line: builtins.match pattern line != null) (lib.splitString "\n" text);

  deployTest = builtins.readFile (src + "/tests/fly-app/deploy.test.js");
  composition = builtins.readFile (src + "/flake/outputs.nix");
  fixtureLock = builtins.fromJSON (builtins.readFile (src + "/tests/fly-app/fixture/flake.lock"));
  rootLock = builtins.fromJSON (builtins.readFile (src + "/flake.lock"));
  fixturePin = fixtureLock.nodes.nixpkgs.locked;
  # Node labels are traversal-order artifacts; resolve the root's direct
  # `nixpkgs` input instead of assuming it owns the plain label.
  rootPin = rootLock.nodes.${rootLock.nodes.root.inputs.nixpkgs}.locked;

  builder = beforeMarker "function buildDeployPackage" (
    afterMarker "function deployPackageExpression" deployTest
  );

  isolatedFixtureFetch =
    contains "builtins.getFlake" deployTest
    || lineMatches ".*'path:'[[:space:]]*\\+[[:space:]]*fixture.*" deployTest
    || lineMatches ".*path:[^'\"]*tests/fly-app/fixture.*" deployTest
    || contains "flake.inputs.nixpkgs" deployTest;

  builderImportsSuppliedSources =
    builder != ""
    && contains "import \${nixLiteral(nixpkgsSource)}" builder
    && contains "import \${publishScript}" builder
    && contains "import \${deployScript}" builder;

  builderAvoidsIsolatedFixture =
    !(contains "getFlake" builder) && !(contains "fixture" builder) && !(contains "path:" builder);

  scriptEnvNames = [
    "FLY_APP_DEPLOY_SCRIPT"
    "FLY_APP_PUBLISH_SCRIPT"
    "FLY_APP_RECONCILE_SCRIPT"
  ];

  scriptFiles = [
    "flakes/fly/scripts/fly-app-deploy.nix"
    "flakes/fly/scripts/fly-app-publish.nix"
    "flakes/fly/scripts/fly-app-reconcile.nix"
  ];
in
{
  suites."root/fly-source".tests = [
    {
      name = "stub builds import a supplied nixpkgs, not the isolated fixture path";
      type = "assertions";
      assertions = {
        "the deploy suite never fetches the isolated fixture as a flake" = !isolatedFixtureFetch;

        "the deploy suite reads the fixture lock and requires the supplied nixpkgs" =
          contains "tests/fly-app/fixture/flake.lock" deployTest
          && contains "inputFromEnvironment('FLY_APP_FIXTURE_NIXPKGS'" deployTest
          && contains "checkPinIdentity('FLY_APP_FIXTURE_NIXPKGS_REV'" deployTest
          && contains "checkPinIdentity('FLY_APP_FIXTURE_NIXPKGS_NARHASH'" deployTest;

        "the deploy builder imports the supplied nixpkgs, publisher, and deploy scripts" =
          builderImportsSuppliedSources;

        "the deploy builder carries no isolated fixture reference" = builderAvoidsIsolatedFixture;
      };
    }
    {
      name = "the fixture pin matches the root input exported by the check";
      type = "assertions";
      assertions = {
        "the consumer fixture lock pins the root nixpkgs revision" = fixturePin.rev == rootPin.rev;

        "the consumer fixture lock pins the root nixpkgs narHash" = fixturePin.narHash == rootPin.narHash;

        "the lock files match the root input the check evaluates with" =
          fixturePin.rev == nixpkgsRev && fixturePin.narHash == nixpkgsNarHash;

        "the composition exports the fixture source and pin identity" =
          contains "FLY_APP_FIXTURE_NIXPKGS = \"\${inputs.nixpkgs}\"" composition
          && contains "FLY_APP_FIXTURE_NIXPKGS_REV = fixturePin.rev" composition
          && contains "FLY_APP_FIXTURE_NIXPKGS_NARHASH = fixturePin.narHash" composition;

        "the composition guards the fixture lock against the root input" =
          contains "tests/fly-app/fixture/flake.lock" composition
          && contains "fixturePinMatches" composition
          && contains "fixturePin.rev == inputs.nixpkgs.rev" composition
          && contains "fixturePin.narHash == inputs.nixpkgs.narHash" composition;
      };
    }
    {
      name = "script inputs are supplied explicitly by the check and test shell";
      type = "assertions";
      assertions = {
        "the deploy, publish, and reconcile script inputs are named in both sources" = lib.all (
          name: contains name deployTest && contains name composition
        ) scriptEnvNames;

        "the test shell reads each script input from the environment" =
          contains "inputFromEnvironment(" deployTest
          && lib.all (name: contains "'${name}'," deployTest) scriptEnvNames;

        "the check exports the repository script paths" =
          contains "export FLY_APP_DEPLOY_SCRIPT=\"$PWD/flakes/fly/scripts/fly-app-deploy.nix\"" composition
          && contains "export FLY_APP_PUBLISH_SCRIPT=\"$PWD/flakes/fly/scripts/fly-app-publish.nix\"" composition
          && contains "export FLY_APP_RECONCILE_SCRIPT=\"$PWD/flakes/fly/scripts/fly-app-reconcile.nix\"" composition;

        "the repository script paths stay the test-shell fallbacks" = lib.all (
          path: contains path deployTest && contains path composition
        ) scriptFiles;
      };
    }
    {
      name = "the legacy Fly runtime lane remains registered and separate";
      type = "assertions";
      assertions = {
        "the composition keeps the Linux deploy runtime suite" =
          contains "fly-app-deploy =" composition
          && contains "node --test tests/fly-app/stub-inputs.test.js tests/fly-app/deploy.test.js" composition
          && contains "FLY_APP_FIXTURE_NIXPKGS = \"\${inputs.nixpkgs}\"" composition;

        "the composition keeps the legacy Fly module, image, and generator checks" =
          contains "fly-app-module = inputs.area-fly.checks." composition
          && contains "fly-app-image = inputs.area-fly.checks." composition
          && contains "fly-app-generator = flyAppGeneratorCheck" composition;
      };
    }
  ];
}
