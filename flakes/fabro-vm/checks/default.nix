{
  pkgs,
  nixpkgs,
  iiiOverlay,
}:
{
  fabro-service-fixture = import ./fabro-service-fixture.nix { inherit pkgs nixpkgs; };
  iii-packages = import ./iii-packages.nix { inherit pkgs nixpkgs iiiOverlay; };
}
