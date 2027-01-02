#!/usr/bin/env bash
# Build hephaestus from this checkout, publish its signed sysupdate release
# through the verified rsync ingress, and install it with systemd-sysupdate.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/hephaestus-update.sh

Build the hephaestus image from the current checkout, publish its signed
sysupdate artifacts through the tailnet rsync ingress (signature-verified
admission and publication into sysupdate's source directory), and install
them with systemd-sysupdate. The host is then rebooted through systemd-boot
into the new UKI: kexec of a UKI hangs on this kernel because
CONFIG_KEXEC_FILE is disabled and kexec-tools loads the .linux section
without the embedded .initrd.

Environment:
  HEPHAESTUS_HOST          SSH destination (default: brandonmcnama@hephaestus.tuxedo-musical.ts.net)
  HEPHAESTUS_OP_REF        LUKS recovery passphrase reference (default: op://Infrastructure/Linux Disk Encryption Recovery Passphrase/password)
  HEPHAESTUS_SOPS_AGE_REF  sops-nix age key reference (default: op://Private/sops-age-key-hephaestus/notesPlain)
  HEPHAESTUS_PKI_REF       Secure Boot PKI item reference (default: op://Infrastructure/Hephaestus Secure Boot PKI)
  HEPHAESTUS_RSYNC_REF     Ingress rsync credential item reference (default: op://Infrastructure/sysupdate rsync password)
  HEPHAESTUS_TARGET        Ingress release target id (default: hephaestus)
  HEPHAESTUS_SERVE_PORT    Tailscale Serve port for the ingress (default: 873)
  HEPHAESTUS_PEER_ID       Host Tailscale peer id (default: resolved from tailscale status)
  HEPHAESTUS_PEER_IPV4     Host tailnet IPv4 (default: resolved from tailscale status)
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
pki_ref=${pki_ref%/}
rsync_ref=${HEPHAESTUS_RSYNC_REF:-'op://Infrastructure/sysupdate rsync password'}
rsync_ref=${rsync_ref%/}
target=${HEPHAESTUS_TARGET:-hephaestus}
serve_port=${HEPHAESTUS_SERVE_PORT:-873}

for command in git jq nix op rsync ssh tailscale; do
  if ! command -v "$command" >/dev/null; then
    echo "hephaestus-update: missing command: $command" >&2
    exit 1
  fi
done

work_dir=$(mktemp -d "${TMPDIR:-/tmp}/hephaestus-update.XXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT

# Fail before the expensive build if the host cannot be reached.
ssh "$host" true

# Use the configured VZ Linux builder for closures and privileged image signing.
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

# The release envelope is signed with the Secure Boot PKI pair, the same
# certificate the host pins for ingress admission.
(
  umask 077
  op read "$pki_ref/db.key" >"$work_dir/db.key"
  op read "$pki_ref/db.pem" >"$work_dir/db.pem"
)

# The ingress upload credential comes from 1Password; the rsync client
# password file must hold only the password, never the user name.
rsync_user=$(op read "$rsync_ref/username")
(
  umask 077
  op read "$rsync_ref/password" >"$work_dir/rsync.pass"
)
if [ -z "$rsync_user" ] || [ ! -s "$work_dir/rsync.pass" ]; then
  echo "hephaestus-update: empty rsync user or password in $rsync_ref" >&2
  exit 1
fi

peer_id=${HEPHAESTUS_PEER_ID:-}
peer_ipv4=${HEPHAESTUS_PEER_IPV4:-}
if [ -z "$peer_id" ] || [ -z "$peer_ipv4" ]; then
  peer_name=${host#*@}
  peer_name=${peer_name%%.*}
  peer_matches=$(tailscale status --json | jq -r --arg name "$peer_name" '
    (.Peer // {}) | to_entries[]
    | select((((.value.DNSName // "") | split(".")[0]) == $name) or ((.value.HostName // "") == $name))
    | .value as $peer
    | ($peer.TailscaleIPs // [])[]
    | select(test("^[0-9]+\\.[0-9]+\\.[0-9]+\\.[0-9]+$"))
    | "\($peer.ID) \(.)"')
  if [ "$(printf '%s\n' "$peer_matches" | grep -c . || true)" != 1 ]; then
    echo "hephaestus-update: expected exactly one tailscale peer named $peer_name; set HEPHAESTUS_PEER_ID and HEPHAESTUS_PEER_IPV4" >&2
    exit 1
  fi
  read -r peer_id peer_ipv4 <<<"$peer_matches"
fi

envelope_dir="${XDG_STATE_HOME:-$HOME/.local/state}/hephaestus-update"
mkdir -p "$envelope_dir"
chmod 0700 "$envelope_dir"
envelope="$envelope_dir/envelope-$version.der"

sender=(nix run "$repo_root/flakes/builders#sysupdate-rsync-sender" --)
sender_common=(
  --target "$target"
  --version "$version"
  --pinned-cert "$work_dir/db.pem"
  --peer-id "$peer_id"
  --peer-ipv4 "$peer_ipv4"
  --port "$serve_port"
  --rsync-user "$rsync_user"
  --password-file "$work_dir/rsync.pass"
  --tailscale "$(command -v tailscale)"
)

if [ -e "$envelope" ]; then
  echo "hephaestus-update: retrying receipt for existing envelope $envelope"
  "${sender[@]}" status "${sender_common[@]}" --envelope "$envelope"
else
  "${sender[@]}" publish "${sender_common[@]}" \
    --root "$work_dir/$root_artifact" \
    --verity "$work_dir/$verity_artifact" \
    --uki "$work_dir/$efi_artifact" \
    --cert "$work_dir/db.pem" \
    --key "$work_dir/db.key" \
    --envelope-out "$envelope"
fi

# Install into the inactive slot and ESP, then make sure the new UKI landed
# before rebooting into it through systemd-boot.
ssh "$host" \
  'sudo /run/current-system/sw/lib/systemd/systemd-sysupdate update --component-all --cleanup=yes'
# shellcheck disable=SC2029  # version is validated digits-and-dots above.
ssh "$host" "sudo sh -s -- '$version'" <<'EOF'
set -- "/boot/EFI/Linux/nixos_$1"*.efi
test -e "$1"
EOF

echo "hephaestus-update: installed $version ($source_commit); rebooting"
ssh "$host" 'sudo systemctl reboot'
