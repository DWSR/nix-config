{ pkgs }:
pkgs.stdenvNoCC.mkDerivation {
  pname = "pi-usage-extension";
  version = "0.11.0";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/@tmustier/pi-usage-extension/-/pi-usage-extension-0.11.0.tgz";
    hash = "sha512-rMlaR2Zrqo3pnh1bQz6vQXfysGNL6qndFKHR2b7iCZDAxbScOkDXikQ9iATB0ncugf7HIklgu/7+X1m7ZPIy9g==";
  };

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
