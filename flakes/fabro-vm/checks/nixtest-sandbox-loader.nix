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
  selector = "fabro-vm/sandbox-loader";
  modules = [ ../tests/nixtest/sandbox-loader.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
