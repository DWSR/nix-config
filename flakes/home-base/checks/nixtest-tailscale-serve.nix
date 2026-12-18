{
  system,
  nixpkgs,
  home-manager,
  nixtest,
  nixtest-support,
}:
let
  pkgs = import nixpkgs { inherit system; };
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "home-base/tailscale-serve";
  modules = [ ../tests/nixtest/tailscale-serve.nix ];
  args = {
    inherit pkgs;
    homeManager = home-manager;
  };
}
