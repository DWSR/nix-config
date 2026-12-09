{
  pkgs,
  nixpkgs,
  homeManager,
  nixtest,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "builders/builder-roles";
  modules = [ ../tests/nixtest/builder-roles.nix ];
  args = {
    inherit pkgs nixpkgs homeManager;
  };
}
