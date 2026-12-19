{
  description = "Shared Nixtest evaluator harness for root and area contract companion apps";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.11";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      # System-independent exports so an area consumes the shared contract
      # adapter and observation collector as a flake input without importing
      # the root repository.
      lib = {
        # Evaluator companion-app harness directory for PYTHONPATH (legacy apps).
        pythonPath = ./lib;
        # `{ pkgs, nixtest, lib ? pkgs.lib }: adapter` for contract checks.
        adapter = import ./lib/nixtest.nix;
      };

      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          nixtest-companion = pkgs.callPackage ./package.nix { };
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
        in
        {
          nixtest-harness = import ./checks/nixtest-harness.nix {
            inherit pkgs;
          };
        }
      );
    };
}
