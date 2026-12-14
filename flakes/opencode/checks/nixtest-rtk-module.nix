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
  selector = "opencode/rtk-module";
  modules = [ ../tests/nixtest/rtk-module.nix ];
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
