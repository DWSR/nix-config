{ pkgs }:
pkgs.stdenvNoCC.mkDerivation {
  pname = "pi-plan";
  version = "0.2.0";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/pi-plan/-/pi-plan-0.2.0.tgz";
    hash = "sha512-SsxL8QL6+dA6WXTcXsCltQFyVcF3NZowtM1zdr2Qvi2vNq44HGhSjYE1c6WQ2NAPkAC9XdXGAs/9zff+5TFmoQ==";
  };

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
