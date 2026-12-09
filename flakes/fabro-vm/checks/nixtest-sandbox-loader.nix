{
  pkgs,
  nixpkgs,
  nixtest,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "fabro-vm/sandbox-loader";
  modules = [ ../tests/nixtest/sandbox-loader.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
