{
  pkgs,
  nixpkgs,
  nixtest,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "fabro-vm/sandbox-pin";
  modules = [ ../tests/nixtest/sandbox-pin.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
