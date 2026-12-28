#!/usr/bin/env bash
# Build hephaestus from this checkout, stage its sysupdate artifacts on the
# host, install them, and kexec into the new UKI without a firmware reboot.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/hephaestus-update.sh

Build the hephaestus image from the current checkout, copy its sysupdate
artifacts to the host, install them with systemd-sysupdate, and kexec into
the new UKI (no firmware reboot).

Environment:
  HEPHAESTUS_HOST          SSH destination (default: brandonmcnama@hephaestus.tuxedo-musical.ts.net)
  HEPHAESTUS_OP_REF        LUKS recovery passphrase reference (default: op://Infrastructure/Linux Disk Encryption Recovery Passphrase/password)
  HEPHAESTUS_SOPS_AGE_REF  sops-nix age key reference (default: op://Private/sops-age-key-hephaestus/notesPlain)
  HEPHAESTUS_PKI_REF       Secure Boot PKI item reference (default: op://Infrastructure/Hephaestus Secure Boot PKI)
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
  echo "hephaestus-update: unexpected argument: $1" >&2
  usage >&2
  exit 2
  ;;
esac

repo_root=$(git rev-parse --show-toplevel)
host=${HEPHAESTUS_HOST:-brandonmcnama@hephaestus.tuxedo-musical.ts.net}
op_ref=${HEPHAESTUS_OP_REF:-'op://Infrastructure/Linux Disk Encryption Recovery Passphrase/password'}
sops_age_ref=${HEPHAESTUS_SOPS_AGE_REF:-op://Private/sops-age-key-hephaestus/notesPlain}
pki_ref=${HEPHAESTUS_PKI_REF:-'op://Infrastructure/Hephaestus Secure Boot PKI'}

for command in git jq nix op rsync ssh; do
  if ! command -v "$command" >/dev/null; then
    echo "hephaestus-update: missing command: $command" >&2
    exit 1
  fi
done

work_dir=$(mktemp -d "${TMPDIR:-/tmp}/hephaestus-update.XXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT

# Fail before the expensive build if the host cannot be reached.
ssh "$host" true

# Keep Linux closure builds off the local builder VM; it is reserved for the
# disposable image-signing VM that build-image launches itself.
external_builders=$(nix config show external-builders | jq -c 'map(.systems = [])')
NIX_CONFIG="external-builders = $external_builders" \
  nix run "$repo_root/flakes/builders#build-image" -- hephaestus \
  --op-ref "$op_ref" \
  --sops-age-ref "$sops_age_ref" \
  --pki-ref "$pki_ref" \
  --repo "$repo_root" \
  --output "$work_dir/hephaestus.img.zst"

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
  echo "hephaestus-update: invalid image version: ${version:-<unset>}" >&2
  exit 1
  ;;
esac

for name in "$root_artifact" "$verity_artifact" "$efi_artifact"; do
  if [ -z "$name" ] || [ ! -f "$work_dir/$name" ]; then
    echo "hephaestus-update: missing sysupdate artifact: ${name:-<unset>}" >&2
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
rsync -a --no-owner --no-group --chmod=F0644 --delete \
  --rsync-path='sudo rsync' -e ssh \
  "$stage_dir/" "$host:/var/lib/sysupdate/"

# Install into the inactive slot and ESP, then make sure the new UKI landed
# before switching to it with kexec.
ssh "$host" \
  'sudo /run/current-system/sw/lib/systemd/systemd-sysupdate update --component-all --cleanup=yes'
# shellcheck disable=SC2029  # version is validated digits-and-dots above.
ssh "$host" "sudo sh -s -- '$version'" <<'EOF'
set -- "/boot/EFI/Linux/nixos_$1"*.efi
test -e "$1"
EOF

echo "hephaestus-update: installed $version ($source_commit); switching with kexec"
ssh "$host" 'sudo systemctl kexec'
