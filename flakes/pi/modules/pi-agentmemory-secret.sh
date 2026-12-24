# shellcheck shell=bash
secret_file=@secretFile@
secret_dir=@secretDir@
mkdir -p "$secret_dir"
secret=$(@timeout@ --kill-after=2s 5s /usr/bin/security find-generic-password \
  -s mcpproxy \
  -a @bearerReference@ \
  -w @keychainPath@ 2>/dev/null) || secret=""
if [ -n "$secret" ]; then
  umask 077
  printf '%s\n' "$secret" > "$secret_file"
  chmod 600 "$secret_file"
else
  rm -f "$secret_file"
fi
unset secret
