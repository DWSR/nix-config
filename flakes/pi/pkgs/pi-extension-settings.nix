{ pkgs }:
pkgs.stdenvNoCC.mkDerivation {
  pname = "pi-extension-settings";
  version = "0.10.0";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/@juanibiapina/pi-extension-settings/-/pi-extension-settings-0.10.0.tgz";
    hash = "sha512-lMfrk+USyNN7s1kvM4Q1ssmByae1Rtv3mSHkgizGgIk0qtFHJpSDYDoe+abXPxmjkQ/y49nkcs9eskQnzT/PWA==";
  };

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
