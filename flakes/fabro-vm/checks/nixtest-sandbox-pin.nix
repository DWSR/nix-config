{
  pkgs,
  nixpkgs,
  nixtest,
  nixtest-support,
}:
let
  adapter = nixtest-support.lib.adapter { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "fabro-vm/sandbox-pin";
  modules = [ ../tests/nixtest/sandbox-pin.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
