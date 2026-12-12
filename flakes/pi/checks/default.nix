# Pi area checks: package provenance. The module-render contract is now the
# focused `nixtest-module-render` check.
{
  pkgs,
  piPackages,
}:
let
  inherit (pkgs) lib;

  expectedSources = builtins.fromJSON (builtins.readFile ../tests/package-metadata.json);

  packageProblems = lib.concatLists (
    lib.mapAttrsToList (
      name: expected:
      let
        package = piPackages.${name};
        inherit (package) src;
        actual = {
          pname = package.pname or null;
          version = package.version or null;
          srcName = builtins.baseNameOf (toString src);
          owner = src.owner or null;
          repo = src.repo or null;
          rev = src.rev or null;
          urls = src.urls or [ ];
          outputHash = src.outputHash or null;
        };
      in
      lib.concatLists (
        lib.mapAttrsToList (
          key: value:
          lib.optional (
            actual.${key} != value
          ) "${name}: expected ${key} ${builtins.toJSON value}, got ${builtins.toJSON actual.${key}}"
        ) (builtins.removeAttrs expected [ "url" ])
      )
      ++ lib.optional (
        (expected.url or null) != null && actual.urls != [ expected.url ]
      ) "${name}: expected source URL ${expected.url}, got ${builtins.toJSON actual.urls}"
    ) expectedSources
  );

  packageFixture =
    pkgs.runCommand "pi-packages-fixture"
      {
        nativeBuildInputs = with pkgs; [
          coreutils
          findutils
          gnugrep
        ];
        PI_AREA_ROOT = ../.;
      }
      ''
        set -euo pipefail
        cd "$PI_AREA_ROOT"

        for file in \
          extensions/pi-mcpproxy-go/index.ts \
          extensions/pi-mcpproxy-go/package.json \
          extensions/pi-mcpproxy-go/package-lock.json \
          pkgs/pi-lens/package-lock.json \
          pkgs/rpiv-todo/package-lock.json \
          pkgs/rpiv-todo/package.json \
          pkgs/rpiv-ask-user-question/package-lock.json; do
          test -f "$file"
        done

        grep -q 'const MCPPROXY_URL = "http://127.0.0.1:8080/mcp"' extensions/pi-mcpproxy-go/index.ts
        grep -q 'await client.listTools()' extensions/pi-mcpproxy-go/index.ts
        grep -q 'pi.registerTool' extensions/pi-mcpproxy-go/index.ts
        grep -q 'session_shutdown' extensions/pi-mcpproxy-go/index.ts
        grep -q '"@modelcontextprotocol/client": "2.4.0"' extensions/pi-mcpproxy-go/package.json
        grep -q '"lockfileVersion": 3' extensions/pi-mcpproxy-go/package-lock.json
        grep -qx 'min-release-age=7' extensions/pi-mcpproxy-go/.npmrc
        grep -qx 'min-release-age=7' pkgs/rpiv-todo/.npmrc

        grep -q '"name": "pi-lens"' pkgs/pi-lens/package-lock.json
        grep -q '"name": "@juicesharp/rpiv-todo"' pkgs/rpiv-todo/package-lock.json
        grep -q '"name": "@juicesharp/rpiv-ask-user-question"' pkgs/rpiv-ask-user-question/package-lock.json
        grep -qF 'cp ''${./pi-lens/package-lock.json} package-lock.json' pkgs/pi-lens.nix
        grep -qF 'cp ''${./rpiv-todo/package-lock.json} package-lock.json' pkgs/rpiv-todo.nix
        grep -qF 'cp ''${./rpiv-ask-user-question/package-lock.json} package-lock.json' pkgs/rpiv-ask-user-question.nix
        grep -qF 'cp index.ts "$out/index.ts"' pkgs/pi-mcpproxy-go.nix
        touch "$out"
      '';
in
{
  pi-packages-fixture =
    assert lib.assertMsg (
      packageProblems == [ ]
    ) "pi-packages-fixture: package provenance mismatch:\n${lib.concatStringsSep "\n" packageProblems}";
    packageFixture;
}
