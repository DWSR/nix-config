{ pkgs }:
pkgs.runCommand "nixtest-harness"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    NIXTEST_HARNESS_DIR = "${../lib}";
  }
  ''
    python3 ${../tests/harness.test.py}
    touch $out
  ''
