{
  system,
  nixpkgs,
  home-manager,
  nixtest,
}:
let
  pkgs = import nixpkgs { inherit system; };
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "home-base/git-clone-isolation";
  modules = [ ../tests/nixtest/git-clone-isolation.nix ];
  args = {
    inherit pkgs;
    homeManager = home-manager;
  };
}
