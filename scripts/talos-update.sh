#!/usr/bin/env bash
# Build Talos, copy its sysupdate artifacts to the host, and install them
# without restarting the running system.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/talos-update.sh

Build the Talos image from this checkout, copy its sysupdate artifacts to the
host, and install them with systemd-sysupdate. The running system is not
restarted; the new image takes effect on a later reboot.

Environment:
  TALOS_HOST          SSH destination (default: brandonmcnama@talos.tuxedo-musical.ts.net)
  TALOS_OP_REF        LUKS recovery passphrase reference (default: op://Infrastructure/Linux Disk Encryption Recovery Passphrase/password)
  TALOS_SOPS_AGE_REF  sops-nix age key reference (default: op://Private/sops-age-key-talos/notesPlain)
  TALOS_PKI_REF       Secure Boot PKI item reference (default: op://Infrastructure/Hephaestus Secure Boot PKI)
EOF
}

case "${1:-}" in
-h | --help)
  usage
  exit 0
  ;;
"")
  ;;
*)
  echo "talos-update: unexpected argument: $1" >&2
  usage >&2
  exit 2
  ;;
esac

repo_root=$(git rev-parse --show-toplevel)
host=${TALOS_HOST:-brandonmcnama@talos.tuxedo-musical.ts.net}
op_ref=${TALOS_OP_REF:-'op://Infrastructure/Linux Disk Encryption Recovery Passphrase/password'}
sops_age_ref=${TALOS_SOPS_AGE_REF:-op://Private/sops-age-key-talos/notesPlain}
pki_ref=${TALOS_PKI_REF:-'op://Infrastructure/Hephaestus Secure Boot PKI'}

for command in git jq nix op rsync ssh; do
  if ! command -v "$command" >/dev/null; then
    echo "talos-update: missing command: $command" >&2
    exit 1
  fi
done

work_dir=$(mktemp -d "${TMPDIR:-/tmp}/talos-update.XXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT

# Fail before the expensive build if the host cannot be reached.
ssh "$host" true

external_builders=$(nix config show external-builders | jq -c 'map(.systems = [])')
NIX_CONFIG="external-builders = $external_builders" \
  nix run "$repo_root/flakes/builders#build-image" -- talos \
  --op-ref "$op_ref" \
  --sops-age-ref "$sops_age_ref" \
  --pki-ref "$pki_ref" \
  --repo "$repo_root" \
  --output "$work_dir/talos.img.zst"

manifest="$work_dir/IMAGE-INFO.txt"
field() {
  sed -n "s/^$1=//p" "$manifest" | head -n 1
}
version=$(field version)
source_commit=$(field source_commit)
root_artifact=$(field sysupdate_root)
verity_artifact=$(field sysupdate_verity)
efi_artifact=$(field sysupdate_efi)

case "$version" in
"" | *[!0-9.]*)
  echo "talos-update: invalid image version: ${version:-<unset>}" >&2
  exit 1
  ;;
esac

for name in "$root_artifact" "$verity_artifact" "$efi_artifact"; do
  case "$name" in
  "" | */* | *\\*)
    echo "talos-update: invalid sysupdate artifact name: ${name:-<unset>}" >&2
    exit 1
    ;;
  esac
  if [ ! -f "$work_dir/$name" ]; then
    echo "talos-update: missing sysupdate artifact: $name" >&2
    exit 1
  fi
done

stage_dir="$work_dir/sysupdate"
mkdir "$stage_dir"
mv -- \
  "$work_dir/$root_artifact" \
  "$work_dir/$verity_artifact" \
  "$work_dir/$efi_artifact" \
  "$stage_dir/"

ssh "$host" 'sudo install -d -m 0755 /var/lib/sysupdate'
rsync -a --no-owner --no-group --chmod=F0644 --rsync-path='sudo rsync' -e ssh \
  "$stage_dir/" "$host:/var/lib/sysupdate/"

ssh "$host" \
  'sudo /run/current-system/sw/lib/systemd/systemd-sysupdate update --component-all --cleanup=yes'

echo "talos-update: installed $version ($source_commit); running system was not restarted"
