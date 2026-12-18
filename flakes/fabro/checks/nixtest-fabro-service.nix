{
  pkgs,
  nixpkgs,
  homeManager,
  nixtest,
  nixtest-support,
  system,
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "fabro/fabro-service";
  modules = [ ../tests/nixtest/fabro-service.nix ];
  args = {
    inherit
      pkgs
      nixpkgs
      homeManager
      system
      ;
  };
}
