{
  pkgs,
  nixtest,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "opencode/subagent-context-budget-module";
  modules = [ ../tests/nixtest/subagent-context-budget-module.nix ];
  args = {
    inherit pkgs;
  };
}
