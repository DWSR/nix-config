{
  pkgs,
  nixtest,
  nixtest-support,
  homeManager,
  ...
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "agentmemory/module-render";
  modules = [ ../tests/nixtest/module-render.nix ];
  args = {
    inherit pkgs homeManager;
  };
}
