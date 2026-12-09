{
  pkgs,
  nixtest,
  nixpkgs,
  overlay,
  upstreamVersion,
  system,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "agentmemory/package-contract";
  modules = [ ../tests/nixtest/package-contract.nix ];
  args = {
    inherit
      pkgs
      nixpkgs
      overlay
      upstreamVersion
      system
      ;
  };
}
