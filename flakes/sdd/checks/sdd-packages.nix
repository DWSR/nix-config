{
  pkgs,
  ...
}:
let
  inherit (pkgs) lib;

  problems =
    lib.optional (
      pkgs.kiro-spec.pname != "kiro-spec"
    ) "kiro-spec: expected pname kiro-spec, got ${pkgs.kiro-spec.pname}"
    ++ lib.optional (
      !(builtins.pathExists "${pkgs.kiro-spec.src}/Cargo.toml")
    ) "kiro-spec: packaged source is missing Cargo.toml"
    ++ lib.optional (
      pkgs.cc-sdd.pname != "cc-sdd"
    ) "cc-sdd: expected pname cc-sdd, got ${pkgs.cc-sdd.pname}";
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

    test -n "$(kiro-spec --version)"
    cc-sdd --help >/dev/null
    cc-sdd-init --help >/dev/null

    test -d "$skills/skills"
    test -d "$skills/kiro-settings/templates"
    test -f "$skills/agents-md"

    kiro_skills="$(
      find "$skills/skills" -mindepth 1 -maxdepth 1 -type d -name 'kiro-*' -print
    )"
    test -n "$kiro_skills"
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

    printf 'sdd-packages: skills=%s\n' "$skills" > "$out"
  ''
