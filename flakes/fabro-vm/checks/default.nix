{
  pkgs,
  nixpkgs,
  iiiOverlay,
}:
{
  boot-image-fixture = import ./boot-image-fixture.nix { inherit pkgs nixpkgs; };
  fabro-service-fixture = import ./fabro-service-fixture.nix { inherit pkgs nixpkgs; };
  iii-packages = import ./iii-packages.nix { inherit pkgs nixpkgs iiiOverlay; };
}
