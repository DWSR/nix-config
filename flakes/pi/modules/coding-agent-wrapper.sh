# shellcheck shell=bash
@envPrelude@

settings_path=@settingsPath@
if [ -n "$settings_path" ]; then
  PI_CODING_AGENT_DIR="${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}"
  config_file="$PI_CODING_AGENT_DIR/settings.json"

  if [ -L "$config_file" ]; then
    rm "$config_file"
  fi

  mkdir -p "$PI_CODING_AGENT_DIR"
  tmp="$(mktemp "$PI_CODING_AGENT_DIR/settings.json.XXXXXX")"

  if [ -f "$config_file" ]; then
    @jq@ -s '.[0] * .[1]' "$config_file" "$settings_path" > "$tmp"
  else
    printf '%s\n' '{}' | @jq@ -s '.[0] * .[1]' - "$settings_path" > "$tmp"
  fi

  chmod 0600 "$tmp"

  if [ ! -f "$config_file" ] || ! cmp -s "$tmp" "$config_file"; then
    mv "$tmp" "$config_file"
  else
    rm "$tmp"
  fi
fi

case "${PI_NONO:-}" in
  "" | 0 | disabled | false | no | off)
    nonoPrefix=()
    ;;
  *)
    nonoPrefix=(@nonoExecutable@ run --profile @nonoProfile@ --allow-cwd --)
    ;;
esac

case "${1-}" in
  install | remove | uninstall | update | list | config | auth | mcp)
    exec "${nonoPrefix[@]}" @piExecutable@ "$@"
    ;;
  *)
    exec "${nonoPrefix[@]}" @piExecutable@ @resourceArgs@ "$@"
    ;;
esac
