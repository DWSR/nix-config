{ pkgs }:
pkgs.buildNpmPackage {
  pname = "pi-mode-switch";
  version = "0.1.5";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/pi-mode-switch/-/pi-mode-switch-0.1.5.tgz";
    hash = "sha512-5pMdg74b+p7FmmvUl6vW7jyRklmHaUosFC/JaU7RjUCpMdD4+n7RakjwEi/aCi2NiVjQUt0l5b/tPIar3UqSgQ==";
  };

  postPatch = ''
    cp ${./pi-mode-switch/package.json} package.json
    cp ${./pi-mode-switch/package-lock.json} package-lock.json
  '';

  npmDepsHash = "sha256-yzadlBtyCZ9+Cli0wPffdCQTEFC3MwXiSE3SVs0cgNY=";
  npmFlags = [ "--legacy-peer-deps" ];
  npmInstallFlags = [ "--legacy-peer-deps" ];
  npmPruneFlags = [
    "--legacy-peer-deps"
    "--omit=dev"
  ];
  dontNpmBuild = true;

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
  '';
}
