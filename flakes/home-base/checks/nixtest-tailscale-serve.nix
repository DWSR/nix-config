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
  selector = "home-base/tailscale-serve";
  modules = [ ../tests/nixtest/tailscale-serve.nix ];
  args = {
    inherit pkgs;
    homeManager = home-manager;
  };
}
