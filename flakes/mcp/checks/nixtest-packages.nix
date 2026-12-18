{
  pkgs,
  nixtest,
  nixtest-support,
  system,
  ...
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "mcp/packages";
  modules = [ ../tests/nixtest/packages.nix ];
  args = {
    inherit pkgs system;
  };
}
