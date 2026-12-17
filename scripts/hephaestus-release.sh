#!/usr/bin/env bash
# hephaestus-release: sign the PE/EFI boot artifacts for hephaestus on the
# current Apple Silicon host.
#
# The sbctl `db` key is injected into a one-shot, networkless
# nix-linux-builder VM through its existing host-backed `buildroot` share
# (/build-info). The VM runs an aarch64-linux bash and sbsigntool from the
# host's /nix/store, signs every supplied `.efi` file, verifies the result with
# sbverify, and powers off; the temporary host directory is deleted on exit.
# Keys never enter /nix/store, /build, or a Nix derivation.
#
# Only PE/EFI files are signed: the UKI (`nixos_<version>.efi`) and the
# systemd-boot binaries (`systemd-bootx64.efi`, `BOOTX64.EFI`). The root ext4
# image and `.verity` tree are not signed; their integrity comes from the
# `roothash=` inside the signed UKI.
#
# Usage:
#   scripts/hephaestus-release.sh --output-dir DIR [--keys-dir DIR] FILE|DIR...
#
# Directories are scanned (non-recursively) for *.efi / *.EFI files. The
# default keys directory is $HOME/scratch/hephaestus-sbctl-pki; either that
# bundle root (containing keys/db/{db.key,db.pem}) or its keys directory
# (containing db/{db.key,db.pem}) is accepted.
#
# Environment overrides:
#   HEPHAESTUS_KEYS_DIR    default key bundle directory
#   NIX_LINUX_BUILDER      builder binary (default /usr/local/lib/nix-linux-builder/nix-linux-builder)
#   NLB_KERNEL, NLB_INITRD override kernel/initrd discovery from `nix config show external-builders`
#
# The script is intentionally outside Nix: signing keys are operator secrets,
# and a signed release step is not a reproducible Nix build.
set -euo pipefail
umask 077

usage() {
  cat <<'EOF'
hephaestus-release - sign hephaestus UKI/systemd-boot PE artifacts in an ephemeral nix-linux-builder VM

Usage:
  hephaestus-release.sh --output-dir DIR [--keys-dir DIR] FILE|DIR...

Options:
  --output-dir DIR   directory to write signed files (created if missing)
  --keys-dir DIR     sbctl PKI bundle root or its keys/ directory
                     (default: $HOME/scratch/hephaestus-sbctl-pki)
  -h, --help         show this help

Directories in FILE|DIR are scanned for *.efi / *.EFI files. Each input must
have a unique basename; output names match input names. Existing outputs are
refused. The recovery passphrase and PK/KEK keys are not used by this script.

Environment:
  HEPHAESTUS_KEYS_DIR  default keys directory
  NIX_LINUX_BUILDER    nix-linux-builder binary
  NLB_KERNEL/NLB_INITRD override guest kernel/initrd discovery
EOF
}

fail() {
  echo "hephaestus-release: error: $*" >&2
  exit 1
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd -P)"

OUT_DIR=""
KEYS_DIR="${HEPHAESTUS_KEYS_DIR:-$HOME/scratch/hephaestus-sbctl-pki}"
INPUT_ARGS=()

while (($# > 0)); do
  case "$1" in
  --output-dir)
    (($# >= 2)) || fail "--output-dir requires a directory"
    OUT_DIR="$2"
    shift 2
    ;;
  --keys-dir)
    (($# >= 2)) || fail "--keys-dir requires a directory"
    KEYS_DIR="$2"
    shift 2
    ;;
  -h | --help)
    usage
    exit 0
    ;;
  --)
    shift
    while (($# > 0)); do
      INPUT_ARGS+=("$1")
      shift
    done
    ;;
  -*)
    fail "unknown option: $1 (try --help)"
    ;;
  *)
    INPUT_ARGS+=("$1")
    shift
    ;;
  esac
done

[[ -n "$OUT_DIR" ]] || fail "--output-dir is required (try --help)"
((${#INPUT_ARGS[@]} > 0)) || fail "provide at least one unsigned EFI file or directory"

if [[ -f "$KEYS_DIR/keys/db/db.key" && -f "$KEYS_DIR/keys/db/db.pem" ]]; then
  KEY_FILE="$KEYS_DIR/keys/db/db.key"
  CERT_FILE="$KEYS_DIR/keys/db/db.pem"
elif [[ -f "$KEYS_DIR/db/db.key" && -f "$KEYS_DIR/db/db.pem" ]]; then
  KEY_FILE="$KEYS_DIR/db/db.key"
  CERT_FILE="$KEYS_DIR/db/db.pem"
else
  fail "no db key/cert pair under $KEYS_DIR (expected keys/db/db.{key,pem} or db/db.{key,pem})"
fi

for secret in "$KEY_FILE" "$CERT_FILE"; do
  [[ -r "$secret" && -s "$secret" ]] || fail "unreadable or empty key material: $secret"
done

key_mode="$(
  python3 - "$KEY_FILE" <<'PY'
import os
import sys
print(f"{os.stat(sys.argv[1]).st_mode & 0o777:03o}")
PY
)"
if [[ ! "$key_mode" =~ ^[0-7]+$ ]] || (((8#$key_mode & 8#077) != 0)); then
  fail "db private key $KEY_FILE must not be group/world accessible (mode $key_mode)"
fi

command -v nix >/dev/null 2>&1 || fail "nix is not on PATH"
command -v python3 >/dev/null 2>&1 || fail "python3 is not on PATH"
command -v sudo >/dev/null 2>&1 || fail "sudo is not on PATH"

if [[ -z "${NIX_LINUX_BUILDER:-}" ]]; then
  NIX_LINUX_BUILDER="/usr/local/lib/nix-linux-builder/nix-linux-builder"
fi
[[ -x "$NIX_LINUX_BUILDER" ]] || fail "nix-linux-builder binary not found or not executable: $NIX_LINUX_BUILDER"

if [[ -z "${NLB_KERNEL:-}" || -z "${NLB_INITRD:-}" ]]; then
  external_builders="$(nix config show external-builders 2>/dev/null || true)"
  [[ -n "$external_builders" ]] || fail "could not read external-builders from nix config"
  kernel_initrd_pair="$(
    python3 - "$external_builders" <<'PY'
import json
import sys

try:
    entries = json.loads(sys.argv[1])
except json.JSONDecodeError as exc:
    print(f"invalid external-builders JSON: {exc}", file=sys.stderr)
    raise SystemExit(1)

for entry in entries:
    args = entry.get("args", [])
    if "--kernel" in args and "--initrd" in args:
        kernel = args[args.index("--kernel") + 1]
        initrd = args[args.index("--initrd") + 1]
        print(f"{kernel}\t{initrd}")
        raise SystemExit(0)

print("no external-builder entry with --kernel and --initrd", file=sys.stderr)
raise SystemExit(1)
PY
  )" || fail "could not find a nix-linux-builder kernel/initrd in external-builders"
  IFS=$'\t' read -r NLB_KERNEL NLB_INITRD <<<"$kernel_initrd_pair"
fi
[[ -n "${NLB_KERNEL:-}" && -r "$NLB_KERNEL" ]] || fail "guest kernel not readable: ${NLB_KERNEL:-}"
[[ -n "${NLB_INITRD:-}" && -r "$NLB_INITRD" ]] || fail "guest initrd not readable: ${NLB_INITRD:-}"

# Expand file/directory inputs and reject unsafe/duplicate basenames before
# any temporary key material is staged.
INPUT_FILES=()
for arg in "${INPUT_ARGS[@]}"; do
  if [[ -d "$arg" ]]; then
    while IFS= read -r found; do
      INPUT_FILES+=("$found")
    done < <(find "$arg" -maxdepth 1 -type f \( -name '*.efi' -o -name '*.EFI' \) | LC_ALL=C sort)
  elif [[ -f "$arg" ]]; then
    INPUT_FILES+=("$arg")
  else
    fail "input does not exist: $arg"
  fi
done

((${#INPUT_FILES[@]} > 0)) || fail "no input EFI files found"

SEEN_BASENAMES=()
for src in "${INPUT_FILES[@]}"; do
  base="${src##*/}"
  [[ "$base" != "." && "$base" != ".." && "$base" != */* ]] || fail "invalid input basename: $base"
  for ((seen_i = 0; seen_i < ${#SEEN_BASENAMES[@]}; seen_i++)); do
    [[ "${SEEN_BASENAMES[seen_i]}" != "$base" ]] || fail "duplicate input basename: $base"
  done
  SEEN_BASENAMES+=("$base")
done

# Resolve tools from the repository's locked nixpkgs for the aarch64-linux
# guest (native; no Rosetta) via the host's external builder.
nix_eval_tool() {
  local attr="$1"
  local expr="(builtins.getFlake \"path:$REPO_ROOT\").inputs.nixpkgs.legacyPackages.aarch64-linux.$attr"
  nix build --no-link --print-out-paths --impure --expr "$expr"
}

BASH_OUT="$(nix_eval_tool bash)"
SBSIGNTOOL_OUT="$(nix_eval_tool sbsigntool)"
[[ -x "$BASH_OUT/bin/bash" ]] || fail "bash tool path missing: $BASH_OUT/bin/bash"
[[ -x "$SBSIGNTOOL_OUT/bin/sbsign" && -x "$SBSIGNTOOL_OUT/bin/sbverify" ]] || {
  fail "sbsigntool paths missing under $SBSIGNTOOL_OUT"
}

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd -P)"

for src in "${INPUT_FILES[@]}"; do
  base="${src##*/}"
  [[ ! -e "$OUT_DIR/$base" ]] || fail "refusing to overwrite existing output: $OUT_DIR/$base"
done

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/hephaestus-release.XXXXXX")"
STAGE="$(cd "$STAGE" && pwd -P)"
cleanup() {
  if [[ -n "${STAGE:-}" && -d "$STAGE" ]]; then
    rm -rf "$STAGE"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

mkdir -p "$STAGE/keys" "$STAGE/in" "$STAGE/out" "$STAGE/build"
cp "$KEY_FILE" "$STAGE/keys/db.key"
cp "$CERT_FILE" "$STAGE/keys/db.pem"
chmod 0600 "$STAGE/keys/db.key" "$STAGE/keys/db.pem"

for src in "${INPUT_FILES[@]}"; do
  base="${src##*/}"
  cp "$src" "$STAGE/in/$base"
  chmod 0600 "$STAGE/in/$base"
done

cat >"$STAGE/sign.sh" <<'GUEST_SCRIPT'
set -euo pipefail
shopt -s nullglob

files=(/build-info/in/*)
if ((${#files[@]} == 0)); then
  echo "hephaestus-release: no input files in /build-info/in" >&2
  exit 1
fi

for src in "${files[@]}"; do
  name="${src##*/}"
  echo "signing $name"
  sbsign \
    --key /build-info/keys/db.key \
    --cert /build-info/keys/db.pem \
    --output "/build-info/out/$name" \
    "$src"
  sbverify --cert /build-info/keys/db.pem "/build-info/out/$name" >/dev/null
done
GUEST_SCRIPT
chmod 0600 "$STAGE/sign.sh"

python3 - "$STAGE" "$BASH_OUT" "$SBSIGNTOOL_OUT" <<'PY'
import json
import os
import sys

stage, bash_out, sbsigntool_out = sys.argv[1:]
spec = {
    "version": 1,
    "system": "aarch64-linux",
    "builder": os.path.join(bash_out, "bin/bash"),
    "args": ["/build-info/sign.sh"],
    "env": {
        "PATH": os.path.join(sbsigntool_out, "bin"),
        "LC_ALL": "C",
    },
    "inputPaths": [bash_out, sbsigntool_out],
    "outputs": {},
    "topTmpDir": stage,
    "tmpDir": os.path.join(stage, "build"),
    "tmpDirInSandbox": "/build",
    "storeDir": "/nix/store",
    "realStoreDir": "/nix/store",
}
with open(os.path.join(stage, "build.json"), "w", encoding="utf-8") as fh:
    json.dump(spec, fh, indent=2)
    fh.write("\n")
PY

echo "hephaestus-release: signing ${#INPUT_FILES[@]} artifact(s) in an offline nix-linux-builder VM"
if [[ "$(id -u)" -eq 0 ]]; then
  "$NIX_LINUX_BUILDER" --kernel "$NLB_KERNEL" --initrd "$NLB_INITRD" --memory-size 8589934592 "$STAGE/build.json"
else
  sudo "$NIX_LINUX_BUILDER" --kernel "$NLB_KERNEL" --initrd "$NLB_INITRD" --memory-size 8589934592 "$STAGE/build.json"
fi

for src in "${INPUT_FILES[@]}"; do
  base="${src##*/}"
  [[ -s "$STAGE/out/$base" ]] || fail "signing did not produce a non-empty output for $base"
  install -m 0644 "$STAGE/out/$base" "$OUT_DIR/$base"
  echo "signed: $OUT_DIR/$base"
done

echo "hephaestus-release: done"
