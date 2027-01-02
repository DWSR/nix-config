{ pkgs }:
pkgs.stdenvNoCC.mkDerivation {
  pname = "pi-autoresearch";
  version = "2.4.0";

  src = pkgs.fetchurl {
    url = "https://registry.npmjs.org/pi-autoresearch/-/pi-autoresearch-2.4.0.tgz";
    hash = "sha512-CMFI8QaGb7DMZxEIRQF96Hi0S1DhD0lBF3vD1ekpnGDLgHuKcbD+yKvYfAMueqYMIVMmNmmhlFV85D2Ere0omQ==";
  };

  postPatch = ''
    cat ${./pi-autoresearch/kiro-rules.md} >> skills/autoresearch-create/SKILL.md
  '';

  installPhase = ''
    mkdir -p "$out"
    cp -R . "$out/"
    grep -qF 'Rules distilled from Kiro' "$out/skills/autoresearch-create/SKILL.md"
  '';
}
