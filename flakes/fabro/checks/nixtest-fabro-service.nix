{
  pkgs,
  nixpkgs,
  homeManager,
  nixtest,
  system,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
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
