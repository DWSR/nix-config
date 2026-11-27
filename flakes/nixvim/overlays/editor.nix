# Editor-only packages consumed by the Nixvim configuration. Root delegates
# this overlay through `custom-packages` at the position the definitions had in
# `overlays/misc.nix`, so the public overlay and package provenance stay the
# same.
final: _prev: {
  shadowenv-vim = final.vimUtils.buildVimPlugin {
    pname = "shadowenv-vim";
    version = "unstable-2024-07-23";

    src = final.fetchFromGitHub {
      owner = "Shopify";
      repo = "shadowenv.vim";
      rev = "c306d272b2280b7163b160fc27630eb9c16a3f4a";
      hash = "sha256-MEcZfUmjXsBXuyeMTUNS778Kq4g4+lJ/NkeXVawoQpA=";
    };
  };
}
