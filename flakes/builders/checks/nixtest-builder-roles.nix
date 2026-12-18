{
  pkgs,
  nixpkgs,
  homeManager,
  nixtest,
  nixtest-support,
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "builders/builder-roles";
  modules = [ ../tests/nixtest/builder-roles.nix ];
  args = {
    inherit pkgs nixpkgs homeManager;
  };
}
