{
  system,
  nixpkgs,
  home-manager,
  root,
}:
let
  pkgs = import nixpkgs { inherit system; };
in
pkgs.runCommand "home-base-tailscale-serve-render-${system}"
  {
    nativeBuildInputs = [
      pkgs.nix
      pkgs.nodejs
    ];
    HOME_BASE_ROOT = root;
    HOME_MANAGER_PATH = home-manager.outPath;
    NIXPKGS_PATH = nixpkgs.outPath;
    # The personal Mac daemon is still the pre-cutover engine during the
    # migration, so the nested Darwin evaluator reads the existing store
    # read-only. The Linux builder's sandbox resolves its ordinary store.
    HOME_BASE_NIX_STORE = if system == "aarch64-darwin" then "local?read-only=true" else "";
  }
  ''
    export HOME=$(mktemp -d)
    export NIX_CONFIG="experimental-features = nix-command flakes"
    node --test ${root}/tests/tailscale-serve/
    touch $out
  ''
