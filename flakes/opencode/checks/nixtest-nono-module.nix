{
  pkgs,
  nixpkgs,
  homeManager,
  nixtest,
  system,
  agentAssets,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "opencode/nono-module";
  modules = [ ../tests/nixtest/nono-module.nix ];
  args = {
    inherit
      pkgs
      nixpkgs
      homeManager
      system
      agentAssets
      ;
  };
}
