{ pkgs }:
pkgs.buildNpmPackage {
  pname = "pi-powerbar";
  version = "0.18.0";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/@juanibiapina/pi-powerbar/-/pi-powerbar-0.18.0.tgz";
    hash = "sha512-+sHSoujK7O2H8jMdfQuwVYrFk/5DwE5Fzbu7K4K9CeFFTwCj32tCrTPFiyLcDEQrtaXskymWrofji/GqB839Tg==";
  };

  postPatch = ''
    cp ${./pi-powerbar/package.json} package.json
    cp ${./pi-powerbar/package-lock.json} package-lock.json
  '';

  npmDepsHash = "sha256-JZ/o81FkJv71W9XoxnOSvqT6YYy6TLMRAeQ2FmdArAU=";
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
