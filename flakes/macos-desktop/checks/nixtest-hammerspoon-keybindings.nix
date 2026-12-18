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
  selector = "macos-desktop/hammerspoon-keybindings";
  modules = [ ../tests/nixtest/hammerspoon-keybindings.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
