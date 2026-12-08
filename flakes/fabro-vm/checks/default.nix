{
  pkgs,
  nixpkgs,
  iiiOverlay,
}:
let
  sandboxPodman = pkgs.callPackage ../sandbox-podman/package.nix { };
  sandboxPodmanImage = pkgs.callPackage ../sandbox-podman/image.nix {
    sandbox-podman = sandboxPodman;
  };

  fixtures = {
    boot-image-fixture = import ./boot-image-fixture.nix { inherit pkgs nixpkgs; };
    fabro-service-fixture = import ./fabro-service-fixture.nix { inherit pkgs nixpkgs; };
    iii-packages = import ./iii-packages.nix { inherit pkgs nixpkgs iiiOverlay; };
    sandbox-loader-fixture = import ./sandbox-loader-fixture.nix { inherit pkgs nixpkgs; };
    sandbox-pin-fixture = import ./sandbox-pin-fixture.nix { inherit pkgs nixpkgs; };
    sandbox-rules-fixture = import ./sandbox-rules-fixture.nix { inherit pkgs nixpkgs; };
  };
in
fixtures
// pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
  iii-podman-sandbox = import ./iii-podman-sandbox.nix {
    inherit
      pkgs
      nixpkgs
      sandboxPodman
      sandboxPodmanImage
      ;
    iiiPackage = pkgs.iii;
    probe = ../tests/iii-podman-sandbox/probe.py;
    probeTest = ../tests/iii-podman-sandbox/probe.test.py;
  };
}
