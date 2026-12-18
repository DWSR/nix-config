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
  selector = "fabro-vm/sandbox-rules";
  modules = [ ../tests/nixtest/sandbox-rules.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
