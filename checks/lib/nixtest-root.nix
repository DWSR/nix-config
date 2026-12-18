# Root-owned Nixtest case registry (spec nixtest-root-contracts, task 1;
# Requirements 2.1-2.4, 4.1-4.3, 5.1, 5.2). Maps named root contract families
# to the foundation adapter and to lazy per-case evaluator companion apps.
# `builtins.mapAttrs` keeps every family value lazy, so listing the registry or
# forcing one family never evaluates another family's modules or probe fixture.
{
  pkgs,
  nixtest,
  cases,
  companions ? { },
  harnessPath,
  lib ? pkgs.lib,
}:
let
  adapter = import ./nixtest.nix { inherit pkgs nixtest lib; };

  mkCheck =
    _name: case:
    adapter.mkContractCheck {
      inherit (case) selector modules;
      args = case.args or { };
      observations = case.observations or null;
    };

  mkManifest =
    _name: case:
    adapter.mkManifest {
      inherit (case) selector modules;
      args = case.args or { };
    };

  mkCompanion =
    _name: companion:
    pkgs.writeShellScript companion.program ''
      export PYTHONPATH=${harnessPath}''${PYTHONPATH:+:$PYTHONPATH}
      export NIXTEST_ROOT_SUITE=${lib.escapeShellArg companion.suite}
      export NIXTEST_ROOT_CASE=${lib.escapeShellArg companion.case}
      export NIXTEST_ROOT_FIXTURE=${lib.escapeShellArg "${companion.fixture}"}
      export NIXTEST_ROOT_CONTROL=${lib.escapeShellArg "${companion.controlFixture}"}
      export NIXTEST_ROOT_EXPECTED_CONTROL=${lib.escapeShellArg (builtins.toJSON companion.expectedControl)}
      export NIXTEST_ROOT_REQUIRED=${lib.escapeShellArg (builtins.toJSON companion.required)}
      export NIXTEST_ROOT_FORBIDDEN=${lib.escapeShellArg (builtins.toJSON (companion.forbidden or [ ]))}
      export NIXTEST_NIX_BIN=${lib.escapeShellArg "${pkgs.nix}/bin/nix"}
      exec ${pkgs.python3}/bin/python3 ${./nixtest-root-probe.py} "$@"
    '';
in
{
  checks = builtins.mapAttrs mkCheck cases;
  manifests = builtins.mapAttrs mkManifest cases;
  apps = builtins.mapAttrs mkCompanion companions;
}
