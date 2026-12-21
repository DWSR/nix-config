{ pkgs }:
# linux-builder-sync-from-1password: refresh the Linux builder's encrypted
# secret stores from 1Password.
#
# This command is the builder-side counterpart of
# flakes/fabro/scripts/fabro-sync-from-1password.nix and
# flakes/builders/scripts/mac-builder-sync-from-1password.nix. It updates the
# builder store and the personal host store without minting, generating, or
# rotating a secret value:
#
#   * secrets/linux-builder.yaml — the builder host's store,
#     encrypted to the operator-provisioned `host_linux_builder` age
#     identity. It holds:
#       - builder-ssh-host-key: the Linux builder's OpenSSH host private key,
#         restored by sops-nix before sshd starts.
#       - builder-authorized-keys: newline-separated public keys of the
#         Fabro and personal-Mac Linux builder clients.
#       - builder-tailscale-oauth-secret: the Tailscale OAuth client secret
#         used by the linux-builder role module (flakes/builders/modules/
#         linux-builder.nix; the retained Lima guest config imports it).
#
#   * secrets/Brandons-MacBook-Pro.yaml — the personal Mac's SSH client key
#     for the Linux builder (reused from the mac builder's client key),
#     merged into the personal host's store and encrypted only to
#     `&host_personal`.
#
# Source material (design's `## Operator Provisioning` section):
#   builder age key          op://Private/sops-age-key-linux-builder/notesPlain
#   builder SSH host key     op://Infrastructure/Linux-Builder Host Key/private key?ssh-format=openssh
#   personal age key         op://Private/sops-age-key-personal/notesPlain
#   authorized public keys   op://Infrastructure/mac-builder authorized keys/notesPlain
#   Tailscale OAuth secret   op://Infrastructure/mac-builder Tailscale OAuth/Client Secret
#   personal client key      op://Infrastructure/mpbezzwylhzlupl7epao2mp5za/private key (reused from mac builder)
#
# Recipient handling: `.sops.yaml` intentionally carries an empty recipient
# list for the builder store because the real `host_linux_builder` public
# key does not exist until the operator provisions the age identity. This
# script derives that recipient from the operator-held private key with
# `age-keygen -y` and passes it to sops with `--age`; a config-only
# encryption therefore fails closed instead of committing a placeholder or
# writing a store that no operator key can decrypt.
#
# Semantics: every value is resolved (and every private key validated)
# before any write, so a missing or invalid input leaves both prior stores
# untouched. Plaintext and encrypted temporary files live in a mode-0700
# directory under secrets/ so the final `mv` is an atomic rename(2) on the
# destination filesystem.
#
# `OP_BIN` is a test seam that lets the fixture suite substitute a mock
# `op`; production runs use the pinned 1Password CLI from runtimeInputs.
#
# Exit codes:
#   0    success
#   1    not inside a git working tree, or invalid invocation
#   2    1Password CLI not authenticated (run `op signin`)
#   3    1Password URI not resolvable or a supplied value is invalid
#   4    sops encryption failed
let
  sopsBin = "${pkgs.sops}/bin/sops";
in
pkgs.writeShellApplication {
  name = "linux-builder-sync-from-1password";
  runtimeInputs = with pkgs; [
    _1password-cli
    age
    coreutils
    git
    gnugrep
    jq
    openssh
    sops
  ];
  text = ''
    case "''${1:-}" in
      ""|--help|-h)
        if [ -n "''${1:-}" ]; then
          cat <<'USAGE'
    linux-builder-sync-from-1password - refresh the Linux builder's encrypted
    secret stores from 1Password.

    Usage:
      linux-builder-sync-from-1password   (no arguments; --help/-h for this text)

    Writes:
      secrets/linux-builder.yaml
      secrets/Brandons-MacBook-Pro.yaml (updates linux-builder-client-key)

    It reads the operator-provisioned values named in the design's
    `## Operator Provisioning` section, validates them, and encrypts each
    store atomically. It does not generate, mint, rotate, or print secrets.

    Exit codes:
      0    success
      1    not inside a git working tree / invalid invocation
      2    1Password CLI not authenticated (run `op signin`)
      3    1Password URI not resolvable or a supplied value is invalid
      4    sops encryption failed
    USAGE
          exit 0
        fi
        ;;
      *)
        echo "linux-builder-sync-from-1password: error: takes no arguments (got \"$1\")" >&2
        echo "  run --help for usage" >&2
        exit 1
        ;;
    esac

    if ! REPO_ROOT="$(git rev-parse --show-toplevel 2>/dev/null)"; then
      echo "linux-builder-sync-from-1password: error: not inside a git working tree" >&2
      echo "  invoke from within the nix-config repository" >&2
      exit 1
    fi

    OP_BIN="''${OP_BIN:-op}"
    if ! command -v "$OP_BIN" >/dev/null 2>&1; then
      echo "linux-builder-sync-from-1password: error: 1Password CLI not found (OP_BIN=$OP_BIN)" >&2
      exit 1
    fi
    if ! "$OP_BIN" whoami >/dev/null 2>&1; then
      echo "linux-builder-sync-from-1password: error: 1Password CLI not authenticated" >&2
      echo "  run \"op signin\" and retry" >&2
      exit 2
    fi

    DEST_BUILDER_REL="secrets/linux-builder.yaml"
    DEST_PERSONAL_REL="secrets/Brandons-MacBook-Pro.yaml"
    DEST_BUILDER="$REPO_ROOT/$DEST_BUILDER_REL"
    DEST_PERSONAL="$REPO_ROOT/$DEST_PERSONAL_REL"
    if [ ! -s "$DEST_PERSONAL" ]; then
      echo "linux-builder-sync-from-1password: error: personal host SOPS store is missing or empty at $DEST_PERSONAL_REL" >&2
      exit 4
    fi

    BUILDER_AGE_KEY_URI="op://Private/sops-age-key-linux-builder/notesPlain"
    BUILDER_HOST_KEY_URI="op://Infrastructure/Linux-Builder Host Key/private key?ssh-format=openssh"
    PERSONAL_AGE_KEY_URI="op://Private/sops-age-key-personal/notesPlain"
    AUTHORIZED_KEYS_URI="op://Infrastructure/mac-builder authorized keys/notesPlain"
    TAILSCALE_SECRET_URI="op://Infrastructure/mac-builder Tailscale OAuth/Client Secret"
    PERSONAL_CLIENT_KEY_URI="op://Infrastructure/mpbezzwylhzlupl7epao2mp5za/private key?ssh-format=openssh"

    tmpdir="$(mktemp -d "$REPO_ROOT/secrets/.linux-builder-sync-XXXXXX")"
    chmod 0700 "$tmpdir"
    trap 'rm -rf "$tmpdir"' EXIT
    builder_age_key="$tmpdir/builder-age.key"
    builder_host_key_file="$tmpdir/builder-host-key"
    personal_age_key="$tmpdir/personal-age.key"
    builder_plaintext="$tmpdir/linux-builder.yaml"
    openssh_private_key_header="-----BEGIN OPENSSH ""PRIVATE KEY-----"
    personal_plaintext="$tmpdir/linux-builder-client.json"

    read_secret() {
      label="$1"
      uri="$2"
      destination="$3"
      if ! "$OP_BIN" read --no-newline "$uri" > "$destination"; then
        echo "linux-builder-sync-from-1password: error: failed to resolve $label" >&2
        echo "  URI: $uri" >&2
        echo "  (item may be missing, field renamed, or vault inaccessible)" >&2
        exit 3
      fi
    }

    read_secret "the Linux builder age key" "$BUILDER_AGE_KEY_URI" "$builder_age_key"
    chmod 0600 "$builder_age_key"
    if ! grep -q '^AGE-SECRET-KEY-' "$builder_age_key"; then
      echo "linux-builder-sync-from-1password: error: the element under" >&2
      echo "  $BUILDER_AGE_KEY_URI is not a well-formed age key file" >&2
      exit 3
    fi
    if ! BUILDER_RECIPIENT="$(age-keygen -y "$builder_age_key" 2>/dev/null)"; then
      echo "linux-builder-sync-from-1password: error: cannot derive the builder recipient" >&2
      echo "  from $BUILDER_AGE_KEY_URI" >&2
      exit 3
    fi
    # Once the operator enrolls the real public recipient in .sops.yaml,
    # the derived recipient must match it. This catches a stale or
    # mismatched age key without printing either value. An absent anchor is
    # the documented pre-provisioning state (see .sops.yaml).
    configured_recipient="$(grep -oE '&host_linux_builder age1[0-9a-z]+' "$REPO_ROOT/.sops.yaml" 2>/dev/null | head -n1 | cut -d' ' -f2 || true)"
    if [[ -n "$configured_recipient" && "$configured_recipient" != "$BUILDER_RECIPIENT" ]]; then
      echo "linux-builder-sync-from-1password: error: the derived builder recipient does not match the host_linux_builder recipient in .sops.yaml" >&2
      echo "  re-check $BUILDER_AGE_KEY_URI and the .sops.yaml anchor" >&2
      exit 3
    fi

    read_secret "the personal host age key" "$PERSONAL_AGE_KEY_URI" "$personal_age_key"
    chmod 0600 "$personal_age_key"
    if ! grep -q '^AGE-SECRET-KEY-' "$personal_age_key"; then
      echo "linux-builder-sync-from-1password: error: the element under" >&2
      echo "  $PERSONAL_AGE_KEY_URI is not a well-formed age key file" >&2
      exit 3
    fi

    authorized_keys_file="$tmpdir/authorized-keys"
    tailscale_secret_file="$tmpdir/tailscale-oauth-secret"
    builder_host_key_check="$tmpdir/builder-host-key-check"
    personal_client_key_file="$tmpdir/personal-client-key"
    read_secret "builder-ssh-host-key" "$BUILDER_HOST_KEY_URI" "$builder_host_key_file"
    read_secret "builder-authorized-keys" "$AUTHORIZED_KEYS_URI" "$authorized_keys_file"
    read_secret "builder-tailscale-oauth-secret" "$TAILSCALE_SECRET_URI" "$tailscale_secret_file"
    read_secret "the personal Linux builder client key" "$PERSONAL_CLIENT_KEY_URI" "$personal_client_key_file"

    # Gather phase: validate every supplied value before writing anything.
    builder_host_key="$(tr -d '\r' < "$builder_host_key_file")"
    printf '%s\n' "$builder_host_key" > "$builder_host_key_check"
    chmod 0600 "$builder_host_key_check"
    if [[ "$(head -n 1 "$builder_host_key_check")" != "$openssh_private_key_header" ]] \
      || ! builder_host_public_key="$(ssh-keygen -y -f "$builder_host_key_check" 2>/dev/null)"; then
      echo "linux-builder-sync-from-1password: error: the Linux builder host key is not a valid OpenSSH private key" >&2
      echo "  Ensure its 1Password reference includes ?ssh-format=openssh" >&2
      echo "  URI: $BUILDER_HOST_KEY_URI" >&2
      exit 3
    fi
    read -r builder_host_key_type builder_host_key_data _ <<< "$builder_host_public_key"
    host_key_pin="$REPO_ROOT/certificates/linux-builder/ssh_host_ed25519_key.pub"
    if [[ ! -r "$host_key_pin" ]]; then
      echo "linux-builder-sync-from-1password: error: the checked-in Linux builder host-key pin is missing" >&2
      echo "  expected: $host_key_pin" >&2
      exit 3
    fi
    host_key_pin_text="$(tr -d '\r' < "$host_key_pin")"
    if [[ "$host_key_pin_text" == *$'\n'* ]]; then
      echo "linux-builder-sync-from-1password: error: the checked-in Linux builder host-key pin must be one line" >&2
      exit 3
    fi
    read -r host_key_pin_type host_key_pin_data _ <<< "$host_key_pin_text"
    if [[ "$builder_host_key_type" != "ssh-ed25519" || "$host_key_pin_type" != "ssh-ed25519" \
      || "$builder_host_key_data" != "$host_key_pin_data" ]]; then
      echo "linux-builder-sync-from-1password: error: the 1Password host key does not match the checked-in Linux builder pin" >&2
      echo "  compare the public half of $BUILDER_HOST_KEY_URI with $host_key_pin" >&2
      exit 3
    fi

    authorized_keys="$(cat "$authorized_keys_file")"
    authorized_keys="''${authorized_keys//$'\r'/}"
    if [[ ! "$authorized_keys" =~ [^[:space:]] ]]; then
      echo "linux-builder-sync-from-1password: error: builder-authorized-keys contains no public keys" >&2
      echo "  URI: $AUTHORIZED_KEYS_URI" >&2
      exit 3
    fi
    if [[ "$authorized_keys" == *"PRIVATE KEY"* ]]; then
      echo "linux-builder-sync-from-1password: error: builder-authorized-keys contains private key material" >&2
      exit 3
    fi
    authorized_count=0
    while IFS= read -r line; do
      line="''${line%$'\r'}"
      [ -n "$line" ] || continue
      read -r key_type key_data _ <<< "$line"
      if [[ ! "$key_type" =~ ^(ssh-|ecdsa-|sk-) || -z "$key_data" ]]; then
        echo "linux-builder-sync-from-1password: error: builder-authorized-keys has an invalid public key line" >&2
        echo "  expected one public key per line" >&2
        exit 3
      fi
      authorized_count=$((authorized_count + 1))
    done <<< "$authorized_keys"
    if [ "$authorized_count" -eq 0 ]; then
      echo "linux-builder-sync-from-1password: error: builder-authorized-keys contains no usable public keys" >&2
      exit 3
    fi

    tailscale_secret="$(cat "$tailscale_secret_file")"
    if [[ -z "$tailscale_secret" || "$tailscale_secret" =~ [[:space:]] ]]; then
      echo "linux-builder-sync-from-1password: error: builder-tailscale-oauth-secret is empty or contains whitespace" >&2
      echo "  URI: $TAILSCALE_SECRET_URI" >&2
      exit 3
    fi

    personal_client_key="$(cat "$personal_client_key_file")"
    personal_client_key="''${personal_client_key//$'\r'/}"
    personal_key_check="$tmpdir/personal-client-check.key"
    printf '%s\n' "$personal_client_key" > "$personal_key_check"
    chmod 0600 "$personal_key_check"
    if [[ "$(head -n 1 "$personal_key_check")" != "$openssh_private_key_header" ]] \
      || ! ssh-keygen -y -f "$personal_key_check" >/dev/null 2>&1; then
      echo "linux-builder-sync-from-1password: error: the personal Linux builder client key is not a valid OpenSSH private key" >&2
      echo "  Ensure its 1Password reference includes ?ssh-format=openssh" >&2
      echo "  URI: $PERSONAL_CLIENT_KEY_URI" >&2
      exit 3
    fi
    rm -f "$personal_key_check"

    # Emit the two plaintext YAML documents. JSON string syntax is valid
    # YAML 1.2, so multi-line public/private keys stay on one physical line
    # and round-trip exactly through sops.
    printf '%s' "$authorized_keys" | jq -Rs . > "$tmpdir/authorized-keys.json"
    printf '%s' "$tailscale_secret" | jq -Rs . > "$tmpdir/tailscale-secret.json"
    printf '%s\n' "$builder_host_key" | jq -Rs . > "$tmpdir/builder-host-key.json"
    printf '%s\n' "$personal_client_key" | jq -Rs . > "$tmpdir/personal-client-key.json"
    {
      printf 'builder-ssh-host-key: '
      tr -d '\n' < "$tmpdir/builder-host-key.json"
      printf '\nbuilder-authorized-keys: '
      tr -d '\n' < "$tmpdir/authorized-keys.json"
      printf '\nbuilder-tailscale-oauth-secret: '
      tr -d '\n' < "$tmpdir/tailscale-secret.json"
      printf '\n'
    } > "$builder_plaintext"
    tr -d '\n' < "$tmpdir/personal-client-key.json" > "$personal_plaintext"
    chmod 0600 "$personal_plaintext"
    unset builder_host_key builder_host_public_key host_key_pin_text authorized_keys tailscale_secret personal_client_key

    # Encrypt both stores to their respective recipients before replacing
    # either destination. The builder recipient is derived from the
    # operator-provisioned age key above; the personal store uses the
    # &host_personal rule in .sops.yaml.
    if ! SOPS_AGE_KEY_FILE="$builder_age_key" ${sopsBin} \
      --config "$REPO_ROOT/.sops.yaml" \
      --filename-override "$DEST_BUILDER_REL" \
      --age "$BUILDER_RECIPIENT" \
      --input-type yaml --output-type yaml --encrypt --in-place "$builder_plaintext"; then
      echo "linux-builder-sync-from-1password: error: sops encryption failed for $DEST_BUILDER_REL" >&2
      exit 4
    fi
    personal_store_tmp="$tmpdir/Brandons-MacBook-Pro.yaml"
    cp "$DEST_PERSONAL" "$personal_store_tmp"
    if ! SOPS_AGE_KEY_FILE="$personal_age_key" ${sopsBin} \
      --config "$REPO_ROOT/.sops.yaml" \
      --filename-override "$DEST_PERSONAL_REL" \
      set --value-file "$personal_store_tmp" \
      '["linux-builder-client-key"]' "$personal_plaintext"; then
      echo "linux-builder-sync-from-1password: error: failed to update the personal host SOPS store" >&2
      exit 4
    fi

    mv "$builder_plaintext" "$DEST_BUILDER"
    mv "$personal_store_tmp" "$DEST_PERSONAL"
    echo "linux-builder-sync-from-1password: wrote $DEST_BUILDER_REL and $DEST_PERSONAL_REL"
    echo "  (builder authorized keys: $authorized_count)"
  '';
}
