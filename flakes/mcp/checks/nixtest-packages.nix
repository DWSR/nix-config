{
  pkgs,
  nixtest,
  system,
  ...
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "mcp/packages";
  modules = [ ../tests/nixtest/packages.nix ];
  args = {
    inherit pkgs system;
  };
}
