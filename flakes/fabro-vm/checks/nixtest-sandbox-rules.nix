{
  pkgs,
  nixpkgs,
  nixtest,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "fabro-vm/sandbox-rules";
  modules = [ ../tests/nixtest/sandbox-rules.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
