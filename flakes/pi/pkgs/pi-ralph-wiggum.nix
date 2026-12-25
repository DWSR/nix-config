{ pkgs }:
pkgs.stdenvNoCC.mkDerivation {
  pname = "pi-ralph-wiggum";
  version = "0.2.6";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/@tmustier/pi-ralph-wiggum/-/pi-ralph-wiggum-0.2.6.tgz";
    hash = "sha512-h1lEKYm+8HmqFquMbBqt17ZeEuWNEaR79AXUaiB9GCBeqR6aEszPZi+gFrBBia+Hnbvc0aU580auezUqPTfI3g==";
  };

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
