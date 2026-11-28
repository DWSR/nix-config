{
  pkgs,
  ...
}:
{
  kiro-spec-cli = import ./kiro-spec-cli.nix { inherit pkgs; };
  sdd-packages = import ./sdd-packages.nix { inherit pkgs; };
}
