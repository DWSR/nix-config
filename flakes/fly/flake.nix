{
  description = "Fly app declaration module, image helpers, and deployment runtime";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/f0b41a99f28c34ffeaff61d4b419afff0516a923";
    nix-snapshotter = {
      url = "github:pdtpartners/nix-snapshotter/8e875fb8eeb28947e2b4c3e7552f511d8d1f405a";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      nix-snapshotter,
      ...
    }:
    let
      system = "aarch64-linux";
      pkgs = import nixpkgs { inherit system; };
      imagePkgs = import nixpkgs {
        inherit system;
        overlays = [ nix-snapshotter.overlays.default ];
      };
      publisher = imagePkgs.callPackage ./scripts/fly-app-publish.nix { };
      reconciler = imagePkgs.callPackage ./scripts/fly-app-reconcile.nix { };
    in
    {
      lib = {
        flyAppModule = ./modules/fly-app.nix;
        mkFlyAppImage = import ./lib/fly-app-image.nix;
        mkFlyApps = import ./lib/fly-apps.nix;
      };

      packages.${system}.fly-app-deploy = imagePkgs.callPackage ./scripts/fly-app-deploy.nix {
        inherit publisher reconciler;
      };

      checks.${system} = {
        fly-app-module = import ./tests/module.test.nix { inherit pkgs; };
        fly-app-image = import ./tests/image.test.nix {
          pkgs = imagePkgs;
          nixSnapshotter = imagePkgs.nix-snapshotter;
        };
        # Small area-local consumer with its own locked graph. Root also
        # evaluates its public consumer fixture; both share the assertion
        # function under tests/consumer rather than each other's lock.
        fly-app-consumer =
          ((import ./tests/consumer/flake.nix).outputs { fly = self; }).checks.${system}.fly-app-consumer;
      };
    };
}
