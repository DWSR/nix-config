{
  description = "Fly app declaration module, image helpers, and deployment runtime";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";
    nix-snapshotter = {
      url = "github:pdtpartners/nix-snapshotter";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # The standalone installer and the host module share one locked source, and
    # root also forces this input to follow its own sops-nix through
    # `area-fly.inputs.sops-nix`. The pin lives in `flake.lock`, not in this
    # URL, so the shared pin can move with one locked update.
    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      nix-snapshotter,
      sops-nix,
      ...
    }:
    let
      inherit (nixpkgs) lib;
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      imageSystem = "aarch64-linux";
      imagePkgs = import nixpkgs {
        system = imageSystem;
        overlays = [ nix-snapshotter.overlays.default ];
      };
      perSystem =
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          sopsInstallSecrets = sops-nix.packages.${system}.sops-install-secrets;
          # The launcher, publisher, and reconciler run on the deploy host.
          # Linux keeps the pinned snapshotter overlay for its nix2container
          # push transport; Darwin uses native skopeo. Image derivations still
          # target aarch64-linux.
          deployPkgs = if system == imageSystem then imagePkgs else pkgs;
          publisher = deployPkgs.callPackage ./scripts/fly-app-publish.nix { };
          reconciler = deployPkgs.callPackage ./scripts/fly-app-reconcile.nix {
            inherit sopsInstallSecrets;
          };
          deploy = deployPkgs.callPackage ./scripts/fly-app-deploy.nix {
            inherit publisher reconciler;
          };
          checks =
            if system == imageSystem then
              {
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
              }
            else
              { };
        in
        {
          packages = {
            fly-app-deploy = deploy;
            fly-oidc-wrapper = pkgs.callPackage ./pkgs/fly-oidc-wrapper { };
            sops-install-secrets = sopsInstallSecrets;
          };
          inherit checks;
        };
    in
    {
      lib = {
        flyAppModule = ./modules/fly-app.nix;
        mkFlyAppImage = import ./lib/fly-app-image.nix;
        mkFlyApps = import ./lib/fly-apps.nix;
      };

      packages = lib.genAttrs systems (system: (perSystem system).packages);

      checks = lib.genAttrs systems (system: (perSystem system).checks);
    };
}
