{ pkgs }:
# hephaestus-sync-from-1password: refresh the physical hephaestus host's
# encrypted secret store from 1Password.
#
# This command is the host-side counterpart of
# flakes/builders/scripts/linux-builder-sync-from-1password.nix: hephaestus is
# the physical Beelink Mini S that carries the linux-builder role (see
# configurations/hephaestus), with its own age recipient committed in
# `.sops.yaml` (`&host_hephaestus`). It updates one store and never mints,
# generates, or rotates a secret value:
#
#   * secrets/hephaestus.yaml — the host's store, encrypted only to
#     `&host_hephaestus`. It holds:
#       - builder-ssh-host-key: hephaestus's own OpenSSH host private key,
#         restored by sops-nix before sshd starts.
#       - builder-authorized-keys: newline-separated public keys allowed to
#         reach the builder account.
#       - builder-tailscale-oauth-secret: the Tailscale OAuth client secret
#         used by configurations/hephaestus to join the tailnet.
#       - grafana-cloud-otel-username: the Grafana Cloud OTLP basic-auth
#         username (instance ID).
#       - grafana-cloud-otel-password: the Grafana Cloud OTLP write token.
#
# Source material (the operator-provisioned 1Password items):
#   host age key            op://Private/sops-age-key-hephaestus/notesPlain
#   host SSH host key       op://Infrastructure/Hephaestus Host Key/private key?ssh-format=openssh
#   authorized public keys  op://Infrastructure/mac-builder authorized keys/notesPlain
#   Tailscale OAuth secret  op://Infrastructure/mac-builder Tailscale OAuth/Client Secret
#   Grafana OTLP username   op://Infrastructure/grafana cloud metrics write token/username
#   Grafana OTLP password   op://Infrastructure/grafana cloud metrics write token/password
#
# Recipient handling: `.sops.yaml` records `&host_hephaestus` as the only
# recipient of `secrets/hephaestus.yaml`. The script derives the recipient
# from the operator-held age key with `age-keygen -y`, refuses to write if
# the derived value disagrees with the committed anchor, and passes the
# verified recipient to sops with `--age`.
#
# Semantics: every value is resolved (and every private key validated)
# before any write, so a missing or invalid input leaves the previous store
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
  name = "hephaestus-sync-from-1password";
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
    hephaestus-sync-from-1password - refresh the hephaestus host's encrypted
    secret store from 1Password.

    Usage:
      hephaestus-sync-from-1password   (no arguments; --help/-h for this text)

    Writes:
      secrets/hephaestus.yaml

    It reads the operator-provisioned values from 1Password, validates them
    against the checked-in host-key pin and the `.sops.yaml` recipient, and
    encrypts the store atomically. It does not generate, mint, rotate, or
    print secrets.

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
        echo "hephaestus-sync-from-1password: error: takes no arguments (got \"$1\")" >&2
        echo "  run --help for usage" >&2
        exit 1
        ;;
    esac

    if ! REPO_ROOT="$(git rev-parse --show-toplevel 2>/dev/null)"; then
      echo "hephaestus-sync-from-1password: error: not inside a git working tree" >&2
      echo "  invoke from within the nix-config repository" >&2
      exit 1
    fi

    OP_BIN="''${OP_BIN:-op}"
    if ! command -v "$OP_BIN" >/dev/null 2>&1; then
      echo "hephaestus-sync-from-1password: error: 1Password CLI not found (OP_BIN=$OP_BIN)" >&2
      exit 1
    fi
    if ! "$OP_BIN" whoami >/dev/null 2>&1; then
      echo "hephaestus-sync-from-1password: error: 1Password CLI not authenticated" >&2
      echo "  run \"op signin\" and retry" >&2
      exit 2
    fi

    DEST_REL="secrets/hephaestus.yaml"
    DEST="$REPO_ROOT/$DEST_REL"

    AGE_KEY_URI="op://Private/sops-age-key-hephaestus/notesPlain"
    HOST_KEY_URI="op://Infrastructure/Hephaestus Host Key/private key?ssh-format=openssh"
    AUTHORIZED_KEYS_URI="op://Infrastructure/mac-builder authorized keys/notesPlain"
    TAILSCALE_SECRET_URI="op://Infrastructure/mac-builder Tailscale OAuth/Client Secret"
    GRAFANA_OTLP_USERNAME_URI="op://Infrastructure/grafana cloud metrics write token/username"
    GRAFANA_OTLP_PASSWORD_URI="op://Infrastructure/grafana cloud metrics write token/password"

    tmpdir="$(mktemp -d "$REPO_ROOT/secrets/.hephaestus-sync-XXXXXX")"
    chmod 0700 "$tmpdir"
    trap 'rm -rf "$tmpdir"' EXIT
    age_key="$tmpdir/hephaestus-age.key"
    host_key_file="$tmpdir/hephaestus-host-key"
    plaintext="$tmpdir/hephaestus.yaml"
    openssh_private_key_header="-----BEGIN OPENSSH ""PRIVATE KEY-----"

    read_secret() {
      label="$1"
      uri="$2"
      destination="$3"
      if ! "$OP_BIN" read --no-newline "$uri" > "$destination"; then
        echo "hephaestus-sync-from-1password: error: failed to resolve $label" >&2
        echo "  URI: $uri" >&2
        echo "  (item may be missing, field renamed, or vault inaccessible)" >&2
        exit 3
      fi
    }

    read_secret "the hephaestus age key" "$AGE_KEY_URI" "$age_key"
    chmod 0600 "$age_key"
    if ! grep -q '^AGE-SECRET-KEY-' "$age_key"; then
      echo "hephaestus-sync-from-1password: error: the element under" >&2
      echo "  $AGE_KEY_URI is not a well-formed age key file" >&2
      exit 3
    fi
    if ! RECIPIENT="$(age-keygen -y "$age_key" 2>/dev/null)"; then
      echo "hephaestus-sync-from-1password: error: cannot derive the host recipient" >&2
      echo "  from $AGE_KEY_URI" >&2
      exit 3
    fi
    configured_recipient="$(tr '\n' ' ' < "$REPO_ROOT/.sops.yaml" 2>/dev/null | grep -oE '&host_hephaestus[[:space:]]+age1[0-9a-z]+' | head -n1 | grep -oE 'age1[0-9a-z]+' || true)"
    if [[ -z "$configured_recipient" ]]; then
      echo "hephaestus-sync-from-1password: error: no &host_hephaestus recipient in .sops.yaml" >&2
      echo "  record the public key derived from $AGE_KEY_URI before syncing" >&2
      exit 3
    fi
    if [[ "$configured_recipient" != "$RECIPIENT" ]]; then
      echo "hephaestus-sync-from-1password: error: the derived host recipient does not match the host_hephaestus recipient in .sops.yaml" >&2
      echo "  re-check $AGE_KEY_URI and the .sops.yaml anchor" >&2
      exit 3
    fi

    authorized_keys_file="$tmpdir/authorized-keys"
    tailscale_secret_file="$tmpdir/tailscale-oauth-secret"
    grafana_username_file="$tmpdir/grafana-otlp-username"
    grafana_password_file="$tmpdir/grafana-otlp-password"
    host_key_check="$tmpdir/hephaestus-host-key-check"
    read_secret "builder-ssh-host-key" "$HOST_KEY_URI" "$host_key_file"
    read_secret "builder-authorized-keys" "$AUTHORIZED_KEYS_URI" "$authorized_keys_file"
    read_secret "builder-tailscale-oauth-secret" "$TAILSCALE_SECRET_URI" "$tailscale_secret_file"
    read_secret "grafana-cloud-otel-username" "$GRAFANA_OTLP_USERNAME_URI" "$grafana_username_file"
    read_secret "grafana-cloud-otel-password" "$GRAFANA_OTLP_PASSWORD_URI" "$grafana_password_file"

    # Gather phase: validate every supplied value before writing anything.
    host_key="$(tr -d '\r' < "$host_key_file")"
    printf '%s\n' "$host_key" > "$host_key_check"
    chmod 0600 "$host_key_check"
    if [[ "$(head -n 1 "$host_key_check")" != "$openssh_private_key_header" ]] \
      || ! host_public_key="$(ssh-keygen -y -f "$host_key_check" 2>/dev/null)"; then
      echo "hephaestus-sync-from-1password: error: the hephaestus host key is not a valid OpenSSH private key" >&2
      echo "  Ensure its 1Password reference includes ?ssh-format=openssh" >&2
      echo "  URI: $HOST_KEY_URI" >&2
      exit 3
    fi
    read -r host_key_type host_key_data _ <<< "$host_public_key"
    host_key_pin="$REPO_ROOT/certificates/hephaestus/ssh_host_ed25519_key.pub"
    if [[ ! -r "$host_key_pin" ]]; then
      echo "hephaestus-sync-from-1password: error: the checked-in hephaestus host-key pin is missing" >&2
      echo "  expected: $host_key_pin" >&2
      exit 3
    fi
    host_key_pin_text="$(tr -d '\r' < "$host_key_pin")"
    if [[ "$host_key_pin_text" == *$'\n'* ]]; then
      echo "hephaestus-sync-from-1password: error: the checked-in hephaestus host-key pin must be one line" >&2
      exit 3
    fi
    read -r host_key_pin_type host_key_pin_data _ <<< "$host_key_pin_text"
    if [[ "$host_key_type" != "ssh-ed25519" || "$host_key_pin_type" != "ssh-ed25519" \
      || "$host_key_data" != "$host_key_pin_data" ]]; then
      echo "hephaestus-sync-from-1password: error: the 1Password host key does not match the checked-in hephaestus pin" >&2
      echo "  compare the public half of $HOST_KEY_URI with $host_key_pin" >&2
      exit 3
    fi

    authorized_keys="$(cat "$authorized_keys_file")"
    authorized_keys="''${authorized_keys//$'\r'/}"
    if [[ ! "$authorized_keys" =~ [^[:space:]] ]]; then
      echo "hephaestus-sync-from-1password: error: builder-authorized-keys contains no public keys" >&2
      echo "  URI: $AUTHORIZED_KEYS_URI" >&2
      exit 3
    fi
    if [[ "$authorized_keys" == *"PRIVATE KEY"* ]]; then
      echo "hephaestus-sync-from-1password: error: builder-authorized-keys contains private key material" >&2
      exit 3
    fi
    authorized_count=0
    while IFS= read -r line; do
      line="''${line%$'\r'}"
      [ -n "$line" ] || continue
      read -r key_type key_data _ <<< "$line"
      if [[ ! "$key_type" =~ ^(ssh-|ecdsa-|sk-) || -z "$key_data" ]]; then
        echo "hephaestus-sync-from-1password: error: builder-authorized-keys has an invalid public key line" >&2
        echo "  expected one public key per line" >&2
        exit 3
      fi
      authorized_count=$((authorized_count + 1))
    done <<< "$authorized_keys"
    if [ "$authorized_count" -eq 0 ]; then
      echo "hephaestus-sync-from-1password: error: builder-authorized-keys contains no usable public keys" >&2
      exit 3
    fi

    tailscale_secret="$(cat "$tailscale_secret_file")"
    if [[ -z "$tailscale_secret" || "$tailscale_secret" =~ [[:space:]] ]]; then
      echo "hephaestus-sync-from-1password: error: builder-tailscale-oauth-secret is empty or contains whitespace" >&2
      echo "  URI: $TAILSCALE_SECRET_URI" >&2
      exit 3
    fi

    grafana_username="$(cat "$grafana_username_file")"
    if [[ -z "$grafana_username" || "$grafana_username" =~ [[:space:]] ]]; then
      echo "hephaestus-sync-from-1password: error: grafana-cloud-otel-username is empty or contains whitespace" >&2
      echo "  URI: $GRAFANA_OTLP_USERNAME_URI" >&2
      exit 3
    fi
    grafana_password="$(cat "$grafana_password_file")"
    if [[ -z "$grafana_password" || "$grafana_password" =~ [[:space:]] ]]; then
      echo "hephaestus-sync-from-1password: error: grafana-cloud-otel-password is empty or contains whitespace" >&2
      echo "  URI: $GRAFANA_OTLP_PASSWORD_URI" >&2
      exit 3
    fi

    # Emit the plaintext YAML document. JSON string syntax is valid YAML 1.2,
    # so multi-line public/private keys stay on one physical line and
    # round-trip exactly through sops.
    printf '%s' "$authorized_keys" | jq -Rs . > "$tmpdir/authorized-keys.json"
    printf '%s' "$tailscale_secret" | jq -Rs . > "$tmpdir/tailscale-secret.json"
    printf '%s' "$grafana_username" | jq -Rs . > "$tmpdir/grafana-username.json"
    printf '%s' "$grafana_password" | jq -Rs . > "$tmpdir/grafana-password.json"
    printf '%s\n' "$host_key" | jq -Rs . > "$tmpdir/host-key.json"
    {
      printf 'builder-ssh-host-key: '
      tr -d '\n' < "$tmpdir/host-key.json"
      printf '\nbuilder-authorized-keys: '
      tr -d '\n' < "$tmpdir/authorized-keys.json"
      printf '\nbuilder-tailscale-oauth-secret: '
      tr -d '\n' < "$tmpdir/tailscale-secret.json"
      printf '\ngrafana-cloud-otel-username: '
      tr -d '\n' < "$tmpdir/grafana-username.json"
      printf '\ngrafana-cloud-otel-password: '
      tr -d '\n' < "$tmpdir/grafana-password.json"
      printf '\n'
    } > "$plaintext"
    unset host_key host_public_key host_key_pin_text authorized_keys tailscale_secret grafana_username grafana_password

    if ! SOPS_AGE_KEY_FILE="$age_key" ${sopsBin} \
      --config "$REPO_ROOT/.sops.yaml" \
      --filename-override "$DEST_REL" \
      --age "$RECIPIENT" \
      --input-type yaml --output-type yaml --encrypt --in-place "$plaintext"; then
      echo "hephaestus-sync-from-1password: error: sops encryption failed for $DEST_REL" >&2
      exit 4
    fi

    mv "$plaintext" "$DEST"
    echo "hephaestus-sync-from-1password: wrote $DEST_REL"
    echo "  (builder authorized keys: $authorized_count)"
  '';
}
