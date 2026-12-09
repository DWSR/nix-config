{
  pkgs,
  nixpkgs,
  nixtest,
}:
let
  adapter = import ./lib/nixtest.nix { inherit pkgs nixtest; };
in
adapter.mkContractCheck {
  selector = "macos-desktop/hammerspoon-keybindings";
  modules = [ ../tests/nixtest/hammerspoon-keybindings.nix ];
  args = {
    inherit pkgs nixpkgs;
  };
}
