# AgentMemory area checks: the operator importer's offline runtime proof. The
# module-render and package-contract Nix cases were ported to the focused
# `nixtest-module-render` and `nixtest-package-contract` checks.
{
  pkgs,
}:
let
  importer = pkgs.callPackage ../scripts/agentmemory-import-obsidian.nix {
    bearerReference = "fixture-bearer";
    restEndpoint = "http://127.0.0.1:3111";
    keychainPath = null;
  };
in
{
  agentmemory-importer-fixture =
    pkgs.runCommand "agentmemory-importer-fixture"
      {
        nativeBuildInputs = with pkgs; [
          coreutils
          gnugrep
          python3
        ];
        importer = "${importer}/bin/agentmemory-import-obsidian";
      }
      ''
        export HOME=$(mktemp -d)
        work="$HOME/work"
        mkdir -p "$work/vault/memories"
        printf '# Note\n\nBody\n' > "$work/vault/memories/note.md"

        "$importer" --help > "$work/help.txt"
        grep -q 'Usage: agentmemory-import-obsidian' "$work/help.txt" && grep -q -- '--dry-run' "$work/help.txt"

        printf '#!/bin/sh\necho invoked >> "$SECURITY_LOG"\nexit 1\n' > "$work/security"
        chmod +x "$work/security"
        export SECURITY_LOG="$work/security.log"
        export AGENTMEMORY_IMPORT_SECURITY_BIN="$work/security"

        "$importer" "$work/vault" --dry-run > "$work/report.json"
        test ! -e "$SECURITY_LOG"
        python3 -c 'import json, sys; report = json.load(open(sys.argv[1])); assert report["dryRun"] is True; assert report["counts"] == {"discovered": 1, "eligible": 1, "imported": 0, "alreadyPresent": 0, "skipped": 0, "failed": 0}; assert report["batches"] == {"submitted": 0, "succeeded": 0, "failed": 0}' "$work/report.json"

        grep -q 'find-generic-password -s mcpproxy -a fixture-bearer' "$importer" && grep -q 'obsidian-importer-deps' "$importer" && grep -q 'agentmemory-import-obsidian.ts' "$importer"
        touch "$out"
      '';
}
