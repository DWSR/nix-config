# Focused conformance gate for the root Nixtest contract adapter
# (spec nixtest-foundation, tasks 1.2 and 2.1; Requirements 1.1-1.4, 2.1-2.4,
# 4.1, 4.2) and the root case registry (spec nixtest-root-contracts, task 1;
# Requirements 2.1-2.4, 4.1-4.3, 5.1, 5.2). The driver evaluates the adapter
# through nested `nix eval` only, so the manifest checks stay offline and never
# start a nested build. The observation adapter checks are ordinary
# dependencies: the passing variants must build, and the failing variants are
# wrapped by `testers.testBuildFailure` so the driver can assert their
# diagnostics without a nested Nix build.
{
  pkgs,
  nixtest,
  system ? pkgs.stdenv.hostPlatform.system,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
  conformanceDir = ../tests/nixtest-migration/conformance;
  observeFixture = conformanceDir + "/fixtures/observe/slot.nix";
  observeObservations = conformanceDir + "/fixtures/observe/passing.json";

  rootFamilies = import ../tests/nixtest-migration/root/families.nix;
  root = import ./lib/nixtest-root.nix {
    inherit pkgs nixtest;
    inherit (rootFamilies) cases companions;
  };
  registrationManifest = pkgs.writeText "nixtest-root-registration-manifest.json" root.manifests.registration.json;

  literalObservations = [
    {
      suite = "Observer Suite";
      case = "filled by observation";
      actual = {
        answer = 42;
      };
    }
    {
      suite = "Observer Suite";
      case = "warning observation";
      actual = {
        status = "success";
        warnings = [
          {
            code = "missing-builder-pin";
            message = "using the default builder";
            streams.stderr = "warning: no pin\n";
          }
        ];
        result = {
          pinned = false;
          value = [
            1
            {
              nested = null;
            }
          ];
        };
      };
    }
  ];

  mkObservedCheck =
    selector: observations:
    adapter.mkContractCheck {
      inherit selector observations;
      modules = [ observeFixture ];
    };

  passingLiteral = mkObservedCheck "conformance/observe-literal" literalObservations;
  passingPath = mkObservedCheck "conformance/observe-path" "${observeObservations}";
  passingRawPath = mkObservedCheck "conformance/observe-raw-path" observeObservations;
  passingDerivation = mkObservedCheck "conformance/observe-derivation" (
    pkgs.writeText "nixtest-observe-derivation.json" (builtins.readFile observeObservations)
  );
  missingFailure = pkgs.testers.testBuildFailure (mkObservedCheck "conformance/observe-missing" [ ]);
  extraFailure = pkgs.testers.testBuildFailure (
    mkObservedCheck "conformance/observe-extra" (
      literalObservations
      ++ [
        {
          suite = "Observer Suite";
          case = "undeclared case";
          actual = null;
        }
      ]
    )
  );
in
pkgs.runCommand "nixtest-conformance"
  {
    nativeBuildInputs = [
      pkgs.nix
      pkgs.python3
    ];
    NIX_BIN = "${pkgs.nix}/bin/nix";
    NIXPKGS_PATH = "${pkgs.path}";
    NIXTEST_LIB_PATH = nixtest.outPath;
    NIXTEST_SOURCE_PATH = nixtest.sourceInfo.outPath;
    ADAPTER_PATH = "${./lib/nixtest.nix}";
    RUNNER = "${adapter.mkRunner { selector = "conformance/runner"; }}";
    SYSTEM = system;
    NIX_TEST_STORE = if pkgs.stdenv.hostPlatform.isDarwin then "local?read-only=true" else "";
    NIXTEST_OBSERVE_PY = "${./lib/nixtest-observe.py}";
    NIXTEST_OBSERVE_FIXTURES = "${conformanceDir}/fixtures/observe";
    NIXTEST_OBSERVE_ADAPTER_LITERAL = "${passingLiteral}";
    NIXTEST_OBSERVE_ADAPTER_PATH = "${passingPath}";
    NIXTEST_OBSERVE_ADAPTER_RAW_PATH = "${passingRawPath}";
    NIXTEST_OBSERVE_ADAPTER_DERIVATION = "${passingDerivation}";
    NIXTEST_OBSERVE_ADAPTER_MISSING = "${missingFailure}";
    NIXTEST_OBSERVE_ADAPTER_EXTRA = "${extraFailure}";
    NIXTEST_ROOT_HELPER = "${./lib}/nixtest-root.nix";
    NIXTEST_ROOT_FAMILIES = "${../tests/nixtest-migration/root}/families.nix";
    NIXTEST_ROOT_FIXTURES = "${../tests/nixtest-migration/root}/fixtures";
    NIXTEST_ROOT_PROBE_APP = "${./lib}/nixtest-root-probe.py";
    NIXTEST_ROOT_README_APP = "${./lib}/nixtest-root-readme.py";
    NIXTEST_ROOT_PIN_APP = "${./lib}/nixtest-root-pin.py";
    NIXTEST_ROOT_LITELLM_CATALOG_APP = "${./lib}/nixtest-root-litellm-catalog.py";
    NIXTEST_ROOT_LITELLM_CATALOG_FIXTURES = "${../tests/nixtest-migration/root}/fixtures/litellm-catalog";
    NIXTEST_ROOT_LITELLM_CATALOG_BASELINE = "${../tests/litellm-routing}/catalog.test.js";
    NIXTEST_ROOT_LITELLM_SERVICE_APP = "${./lib}/nixtest-root-litellm-service.py";
    NIXTEST_ROOT_LITELLM_SERVICE_FIXTURES = "${../tests/nixtest-migration/root}/fixtures/litellm-service";
    NIXTEST_ROOT_LITELLM_SERVICE_BASELINE = "${../tests/litellm-service}/hm-render.test.js";
    NIXTEST_ROOT_GIT_MCP_SIGNING_APP = "${./lib}/nixtest-root-git-mcp-signing.py";
    NIXTEST_ROOT_GIT_MCP_SIGNING_FIXTURES = "${../tests/nixtest-migration/root}/fixtures/git-mcp-signing";
    NIXTEST_ROOT_GIT_MCP_SIGNING_BASELINE = "${../tests/git-mcp}/hm-render.test.js";
    NIXTEST_ROOT_GIT_MCP_SOURCE_SCANNER = "${./lib}/nixtest-root-git-mcp-source.py";
    NIXTEST_ROOT_GIT_MCP_SOURCE_FIXTURES = "${../tests/nixtest-migration/root}/fixtures/git-mcp-source";
    NIXTEST_ROOT_GIT_MCP_SOURCE_BASELINE = "${../tests/git-mcp}/hm-render.test.js";
    NIXTEST_ROOT_GIT_MCP_SOURCE_SOURCE = "${../flake/outputs.nix}";
    NIXTEST_ROOT_POISONED_HOST = "${../tests/nixtest-migration/root}/fixtures/poisoned-host.nix";
    NIXTEST_ROOT_REGISTRATION_MANIFEST = "${registrationManifest}";
    NIXTEST_ROOT_REGISTRATION_APP = "${root.apps.registration}";
    NIXTEST_ROOT_REGISTRATION_CHECK = "${root.checks.registration}";
    NIXTEST_ROOT_REGISTRATION_DRV = root.checks.registration.drvPath;
    NIXTEST_ROOT_REGISTRATION_OWNER = rootFamilies.registration.owner;
    NIXTEST_ROOT_REGISTRATION_SUITE = rootFamilies.registration.suite;
    NIXTEST_ROOT_REGISTRATION_IDENTITY_CASE = rootFamilies.registration.identityCase;
    NIXTEST_ROOT_REGISTRATION_CASE = rootFamilies.registration.case;
    NIXTEST_ROOT_REGISTRATION_COMPANION = rootFamilies.registration.companion;
    NIXTEST_ROOT_REGISTRATION_REJECTION = rootFamilies.registration.rejection;
    NIXTEST_ROOT_REGISTRATION_OBSERVATION = builtins.toJSON (
      builtins.head rootFamilies.cases.registration.observations
    );
  }
  ''
    export HOME=$(mktemp -d)
    export NIX_CONFIG="experimental-features = nix-command flakes"
    python3 ${conformanceDir}/conformance.test.py
    python3 ${conformanceDir}/observe.test.py
    python3 ${../tests/nixtest-migration/root}/root-conformance.test.py
    python3 ${../tests/nixtest-migration/root}/probe-app.test.py
    python3 ${../tests/nixtest-migration/root}/readme-app.test.py
    python3 ${../tests/nixtest-migration/root}/pin-app.test.py
    python3 ${../tests/nixtest-migration/root}/litellm-catalog-app.test.py
    python3 ${../tests/nixtest-migration/root}/litellm-service-app.test.py
    python3 ${../tests/nixtest-migration/root}/git-mcp-signing-app.test.py
    python3 ${../tests/nixtest-migration/root}/git-mcp-source-scanner.test.py
    touch $out
  ''
