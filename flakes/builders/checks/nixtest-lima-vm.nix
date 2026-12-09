{
  pkgs,
  homeManager,
  nixtest,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "builders/lima-vm";
  modules = [ ../tests/nixtest/lima-vm.nix ];
  args = {
    inherit pkgs homeManager;
  };
}
