{
  pkgs,
  source ? pkgs.fetchFromGitHub {
    owner = "nicobailon";
    repo = "pi-subagents";
    rev = "f8248a7d0851df3dec8313764bd0be89d261003d";
    hash = "sha256-I8vK89gZ2o6nTL3N0vvE2/BHJVGJMS4m/VspBlsGYvE=";
  },
}:
pkgs.buildNpmPackage {
  pname = "pi-subagents";
  version = "0.90.0";
  src = source;

  npmDepsHash = "sha256-qtYTJJ+BN715N9tzLOOPyAM5wymO0jfbVPi0HtRNkZo=";
  dontNpmBuild = true;

  installPhase = ''
    npm prune --omit=dev --ignore-scripts
    mkdir -p "$out"
    cp index.ts package.json package-lock.json README.md CHANGELOG.md "$out/"
    cp -R agents docs prompts skills src "$out/"
    cp -R ./*.mjs ./*.cjs "$out/"
    cp -R node_modules "$out/node_modules"
  '';
}
