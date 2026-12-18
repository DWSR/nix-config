{
  pkgs,
  nixtest,
  nixtest-support,
  system,
  nix-darwin,
  sops-nix,
  ...
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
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
