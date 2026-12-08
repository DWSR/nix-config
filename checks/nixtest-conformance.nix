# Focused conformance gate for the root Nixtest contract adapter
# (spec nixtest-foundation, tasks 1.2 and 2.1; Requirements 1.1-1.4, 2.1-2.4,
# 4.1, 4.2). The driver evaluates the adapter through nested `nix eval` only,
# so the manifest checks stay offline and never start a nested build. The
# observation adapter checks are ordinary dependencies: the passing variants
# must build, and the failing variants are wrapped by `testers.testBuildFailure`
# so the driver can assert their diagnostics without a nested Nix build.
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
  }
  ''
    export HOME=$(mktemp -d)
    export NIX_CONFIG="experimental-features = nix-command flakes"
    python3 ${conformanceDir}/conformance.test.py
    python3 ${conformanceDir}/observe.test.py
    touch $out
  ''
