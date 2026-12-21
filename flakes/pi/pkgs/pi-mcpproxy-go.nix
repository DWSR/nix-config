{
  pkgs,
  src,
}:
pkgs.buildNpmPackage {
  pname = "pi-mcpproxy-go";
  version = "0.1.0";
  inherit src;

  npmDepsHash = "sha256-/hEkpS3sPut7mgsQCHl1EPInl32EdUjOcLgm+cwt5KU=";
  dontNpmBuild = true;

  installPhase = ''
    mkdir -p "$out"
    cp index.ts "$out/index.ts"
    cp -R node_modules "$out/node_modules"
  '';
}
