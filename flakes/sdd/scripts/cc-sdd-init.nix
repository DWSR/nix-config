{
  pkgs,
  cc-sdd-skills,
  kiro-spec ? pkgs.kiro-spec,
}:
# cc-sdd-init: per-project bootstrap for the Kiro template tree.
# The implementation lives in the area's Rust kiro-spec CLI; this package is
# only the thin wrapper that bakes in the cc-sdd template tree and version.
pkgs.runCommand "cc-sdd-init"
  {
    nativeBuildInputs = [ pkgs.makeWrapper ];
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${kiro-spec}/bin/kiro-spec "$out/bin/cc-sdd-init" \
      --add-flags cc-sdd-init \
      --set CC_SDD_SKILLS ${cc-sdd-skills} \
      --set CC_SDD_VERSION ${cc-sdd-skills.version}
  ''
