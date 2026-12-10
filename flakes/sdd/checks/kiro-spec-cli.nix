{
  pkgs,
  ...
}:
pkgs.runCommand "kiro-spec-cli"
  {
    nativeBuildInputs = [
      pkgs.bash
      pkgs.coreutils
      pkgs.diffutils
      pkgs.findutils
      pkgs.gnugrep
      pkgs.kiro-spec
    ];
  }
  ''
    set -euo pipefail
    export LC_ALL=C

    # The corpus is area-local: no root `.kiro`, no network. Copy it out of
    # the store so the before/after digest proves the read commands do not
    # modify the input tree.
    root="$(mktemp -d)"
    cp -R ${../tests/corpus}/. "$root/"
    chmod -R u+w "$root"

    work="$(mktemp -d)"
    fail() {
      printf 'kiro-spec-cli: %s\n' "$1" >&2
      if [ -n "''${stderr:-}" ] && [ -s "$stderr" ]; then
        printf '%s\n' '--- stderr ---' >&2
        cat "$stderr" >&2
      fi
      exit 1
    }

    hash_corpus() {
      (
        cd "$root/.kiro/specs"
        find . -type f -print0 | sort -z | xargs -0 -r sha256sum
      )
    }

    run_read_twice() {
      local command="$1"
      shift
      local first_status=0
      local second_status=0

      stdout="$work/first.out"
      stderr="$work/first.err"
      kiro-spec --root "$root" "$@" "$command" \
        >"$stdout" 2>"$stderr" || first_status=$?

      [ "$first_status" -eq 0 ] || fail "$command exited $first_status (expected 0)"
      [ -s "$stdout" ] || fail "$command produced no stdout"
      [ ! -s "$stderr" ] || fail "$command wrote to stderr"

      kiro-spec --root "$root" "$@" "$command" \
        >"$work/second.out" 2>"$work/second.err" || second_status=$?

      [ "$second_status" -eq 0 ] || fail "$command exited $second_status on the second run"
      [ ! -s "$work/second.err" ] || fail "$command wrote to stderr on the second run"
      cmp -s "$stdout" "$work/second.out" || fail "$command repeated output differs"
    }

    kiro-spec --version | grep -qx 'kiro-spec 0.1.0'

    before="$(hash_corpus)"
    run_read_twice list
    for command in tasks next status validate; do
      run_read_twice "$command" --spec sdd-fixture
    done
    after="$(hash_corpus)"
    [ "$before" = "$after" ] || fail "read commands modified the copied corpus"

    # Negative: a missing spec must fail by name, not print a result document.
    if kiro-spec --root "$root" --spec missing tasks >"$work/missing.out" 2>"$work/missing.err"; then
      fail "missing spec unexpectedly succeeded"
    fi
    [ ! -s "$work/missing.out" ] || fail "missing spec wrote stdout"
    grep -q 'missing' "$work/missing.err" || fail "missing spec error does not name the spec"

    # Negative: a malformed fixture must report a validation error and exit 1.
    malformed=${../scripts/kiro-spec/tests/fixtures/malformed/malformed}
    if kiro-spec --root "$malformed" --spec malformed validate \
      >"$work/malformed.out" 2>"$work/malformed.err"; then
      fail "malformed fixture unexpectedly validated"
    fi
    grep -q 'tasks.md' "$work/malformed.out" || fail "malformed validation did not report tasks.md"
    grep -q 'error' "$work/malformed.out" || fail "malformed validation did not report an error"

    printf 'kiro-spec-cli: packaged binary read five local-corpus commands deterministically\n' > "$out"
  ''
