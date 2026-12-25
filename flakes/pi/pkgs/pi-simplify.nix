{ pkgs }:
pkgs.stdenvNoCC.mkDerivation {
  pname = "pi-simplify";
  version = "0.2.3";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/pi-simplify/-/pi-simplify-0.2.3.tgz";
    hash = "sha512-9dxsXiGmO7DmjguC4Bk/lu7IYlYt0x1m2VneUpIGSQspx4BtshBgt+Vb8xvoxXc/Ugif7/sdwcbf7TgULqiSHg==";
  };

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
