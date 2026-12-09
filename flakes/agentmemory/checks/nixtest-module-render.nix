{
  pkgs,
  nixtest,
  homeManager,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "agentmemory/module-render";
  modules = [ ../tests/nixtest/module-render.nix ];
  args = {
    inherit pkgs homeManager;
  };
}
