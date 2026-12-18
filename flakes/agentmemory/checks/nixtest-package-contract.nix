{
  pkgs,
  nixtest,
  nixtest-support,
  nixpkgs,
  overlay,
  upstreamVersion,
  system,
  ...
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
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
