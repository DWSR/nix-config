# Focused root Git MCP source-contract check (spec nixtest-root-contracts,
# task 2.10; Requirements 1.1-1.4, 3.1-3.3, 4.1-4.4, 5.1-5.3).
#
# The scanner reads the actual `flake/outputs.nix` composition and the fixed
# source fixtures. It tokenizes Nix source with real string, comment,
# indented-string, interpolation, and shell-heredoc semantics, selects the
# direct `git-mcp = pkgs.runCommand "git-mcp"` binding in
# `checks = forAllSystems (...)`, and compares its direct nativeBuildInputs
# and executable command order. The legacy `git-mcp` runtime check and its Go
# and Node suites stay untouched; this check never executes them or reads a
# secret.
{
  pkgs,
  nixtest,
  lib ? pkgs.lib,
}:
let
  adapter = import ../../flakes/nixtest-support/lib/nixtest.nix { inherit pkgs nixtest lib; };
  selector = "root/git-mcp-source";
  fixtures = ../../tests/nixtest-migration/root/fixtures/git-mcp-source;
  manifest = adapter.mkManifest {
    inherit selector;
    modules = [ ../../tests/nixtest-migration/root/git-mcp-source.nix ];
    args = { };
  };
  manifestFile = pkgs.writeText "nixtest-root-git-mcp-source-manifest.json" manifest.json;
  runner = adapter.mkRunner { inherit selector; };
  observations =
    pkgs.runCommand "nixtest-root-git-mcp-source-observations"
      {
        nativeBuildInputs = [
          pkgs.python3
          pkgs.nix
        ];
        PYTHONPATH = "${../../flakes/nixtest-support/lib}";
      }
      ''
        python3 ${../lib/nixtest-root-git-mcp-source.py} \
          --source ${../../flake/outputs.nix} \
          --fixtures ${fixtures} \
          --nix-instantiate ${pkgs.nix}/bin/nix-instantiate \
          --output $out
      '';
in
pkgs.runCommand "nixtest-root-git-mcp-source" { } ''
  work=$(mktemp -d)
  ${pkgs.python3}/bin/python3 ${../../flakes/nixtest-support/lib/nixtest-observe.py} \
    --manifest ${manifestFile} \
    --observations ${observations} \
    --output "$work/manifest.json"
  ${runner} "$work/manifest.json"
  touch $out
''
