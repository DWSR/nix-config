{
  pkgs,
  homeManager,
  nixtest,
  nixtest-support,
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "builders/lima-vm";
  modules = [ ../tests/nixtest/lima-vm.nix ];
  args = {
    inherit pkgs homeManager;
  };
}
