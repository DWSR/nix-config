{
  pkgs,
  ...
}:
let
  inherit (pkgs) lib;

  expectedCcSddVersion = "3.0.2";
  expectedKiroSpecVersion = "0.1.0";
  expectedCcSddUrl = "https://registry.npmjs.org/cc-sdd/-/cc-sdd-${expectedCcSddVersion}.tgz";

  problems =
    lib.optional (
      pkgs.kiro-spec.pname != "kiro-spec"
    ) "kiro-spec: expected pname kiro-spec, got ${pkgs.kiro-spec.pname}"
    ++ lib.optional (
      pkgs.kiro-spec.version != expectedKiroSpecVersion
    ) "kiro-spec: expected version ${expectedKiroSpecVersion}, got ${pkgs.kiro-spec.version}"
    ++ lib.optional (
      !(builtins.pathExists "${pkgs.kiro-spec.src}/Cargo.toml")
    ) "kiro-spec: packaged source is missing Cargo.toml"
    ++ lib.optional (
      pkgs.cc-sdd.pname != "cc-sdd"
    ) "cc-sdd: expected pname cc-sdd, got ${pkgs.cc-sdd.pname}"
    ++ lib.optional (
      pkgs.cc-sdd.version != expectedCcSddVersion
    ) "cc-sdd: expected version ${expectedCcSddVersion}, got ${pkgs.cc-sdd.version}"
    ++ lib.optional (
      (pkgs.cc-sdd.src.url or null) != expectedCcSddUrl
    ) "cc-sdd: expected source ${expectedCcSddUrl}, got ${pkgs.cc-sdd.src.url or "missing"}"
    ++ lib.optional (
      pkgs.cc-sdd-skills.version != expectedCcSddVersion
    ) "cc-sdd-skills: expected version ${expectedCcSddVersion}, got ${pkgs.cc-sdd-skills.version}";
in
assert lib.assertMsg (
  problems == [ ]
) "sdd-packages: package provenance mismatch:\n${lib.concatStringsSep "\n" problems}";
pkgs.runCommand "sdd-packages"
  {
    nativeBuildInputs = [
      pkgs.bash
      pkgs.cc-sdd
      pkgs.cc-sdd-skills
      pkgs.coreutils
      pkgs.findutils
      pkgs.gnugrep
      pkgs.kiro-spec
      (import ../scripts/cc-sdd-init.nix {
        inherit pkgs;
        inherit (pkgs) cc-sdd-skills;
      })
    ];
    skills = "${pkgs.cc-sdd-skills}";
  }
  ''
    set -euo pipefail
    export LC_ALL=C

    kiro-spec --version | grep -qx 'kiro-spec ${expectedKiroSpecVersion}'
    cc-sdd --help >/dev/null
    cc-sdd-init --help >/dev/null

    test -d "$skills/skills"
    test -d "$skills/kiro-settings/templates"
    test -f "$skills/agents-md"

    skill_count="$(
      find "$skills/skills" -mindepth 1 -maxdepth 1 -type d -print \
        | wc -l | tr -d ' '
    )"
    test "$skill_count" -eq 17
    find "$skills/skills" -mindepth 1 -maxdepth 1 -type d -print \
      | while IFS= read -r skill; do
          name="$(basename "$skill")"
          case "$name" in
            kiro-*) ;;
            *)
              printf 'sdd-packages: unexpected non-kiro skill %s\n' "$name" >&2
              exit 1
              ;;
          esac
        done

    printf 'sdd-packages: kiro-spec=%s cc-sdd=%s skills=%s (%s kiro skills)\n' \
      "${expectedKiroSpecVersion}" "${expectedCcSddVersion}" "$skills" "$skill_count" > "$out"
  ''
