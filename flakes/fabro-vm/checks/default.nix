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
# The reference image and the disposable Podman/iii fixture are
# `aarch64-linux` artifacts (spec iii-podman-sandbox, tasks 1.2 and 1.3), so
# they join the check set only on that delivery platform.
// pkgs.lib.optionalAttrs (pkgs.stdenv.hostPlatform.system == "aarch64-linux") {
  sandbox-podman-image = import ./sandbox-podman-image.nix { inherit nixpkgs; };
  iii-podman-sandbox = import ./iii-podman-sandbox.nix { inherit pkgs; };
}
