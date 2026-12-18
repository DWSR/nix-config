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
      # System-independent path export: consumers put this directory on
      # PYTHONPATH so a companion app imports the shared harness without
      # importing the root repository.
      lib.pythonPath = ./lib;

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
