{
  pkgs,
  nixpkgs,
  iiiOverlay,
}:
{
  boot-image-fixture = import ./boot-image-fixture.nix { inherit pkgs nixpkgs; };
  fabro-service-fixture = import ./fabro-service-fixture.nix { inherit pkgs nixpkgs; };
  iii-packages = import ./iii-packages.nix { inherit pkgs nixpkgs iiiOverlay; };
  sandbox-loader-fixture = import ./sandbox-loader-fixture.nix { inherit pkgs nixpkgs; };
  sandbox-pin-fixture = import ./sandbox-pin-fixture.nix { inherit pkgs nixpkgs; };
  sandbox-rules-fixture = import ./sandbox-rules-fixture.nix { inherit pkgs nixpkgs; };
}
# The reference image is an `aarch64-linux` artifact (spec iii-podman-sandbox,
# task 1.2), so it joins the check set only on that delivery platform.
// pkgs.lib.optionalAttrs (pkgs.stdenv.hostPlatform.system == "aarch64-linux") {
  sandbox-podman-image = import ./sandbox-podman-image.nix { inherit nixpkgs; };
}
