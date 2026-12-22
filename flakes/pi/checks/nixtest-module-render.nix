{
  pkgs,
  nixtest,
  nixtest-support,
  darwinPkgs,
  homeManager,
  system,
  piModule,
  piPackages,
  agentInstructions,
  agentSkills,
  ...
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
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
      agentSkills
      ;
  };
}
