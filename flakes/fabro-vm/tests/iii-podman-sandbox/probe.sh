# Invoke one function on a running iii engine and print the reply.
#
#   probe.sh <engine-url> <function-id> [json-payload] [timeout-ms]
#
# Exit status is the CLI's own: zero with the reply on stdout, nonzero with the
# invocation error on stdout/stderr. Callers assert the contract code from the
# printed error instead of inventing a second exit-code table. Every public
# call in the cheap fixture and in the later private smoke client goes through
# this wrapper, so the transport flag and the timeout are chosen in one place.
set -euo pipefail

engine_url="${1:?engine url, for example ws://127.0.0.1:49134}"
function_id="${2:?function id, for example sandbox::adapter::info}"
payload="${3:-{\}}"
timeout_ms="${4:-10000}"

exec iii call "$function_id" \
  --engine "$engine_url" \
  --json "$payload" \
  --timeout-ms "$timeout_ms"
