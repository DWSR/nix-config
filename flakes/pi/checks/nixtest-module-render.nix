{
  pkgs,
  nixtest,
  darwinPkgs,
  homeManager,
  system,
  piModule,
  piPackages,
  agentInstructions,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "pi/module-render";
  modules = [ ../tests/nixtest/module-render.nix ];
  args = {
    inherit
      pkgs
      darwinPkgs
      homeManager
      system
      piModule
      piPackages
      agentInstructions
      ;
  };
}
