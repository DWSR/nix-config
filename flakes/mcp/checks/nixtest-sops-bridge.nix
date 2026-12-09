{
  pkgs,
  nixtest,
  system,
  nix-darwin,
  sops-nix,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "mcp/sops-bridge";
  modules = [ ../tests/nixtest/sops-bridge.nix ];
  args = {
    inherit
      pkgs
      system
      ;
    nixDarwin = nix-darwin;
    sopsNix = sops-nix;
  };
}
