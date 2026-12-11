# Local rootless Podman in the sandbox account's private context.
#
#   sandbox-podman <podman arguments>
#
# Every fixture step - preload, inspect, run, and cleanup - goes through this
# wrapper, so the private configuration, store, runtime directory, and
# inherited environment are identical each time. It never selects a remote
# endpoint and never inherits Podman connection or override variables from the
# invoking shell. `@name@` tokens are substituted by the check that builds it.
set -euo pipefail

unset CONTAINER_HOST CONTAINER_CONNECTION DOCKER_HOST CONTAINERS_CONF_OVERRIDE

export HOME="@home@"
export XDG_CONFIG_HOME="@configHome@"
export XDG_DATA_HOME="@dataHome@"
export XDG_STATE_HOME="@stateHome@"
export XDG_CACHE_HOME="@cacheHome@"
export XDG_RUNTIME_DIR="@runtimeDir@"
export TMPDIR="@tmpDir@"
export CONTAINERS_CONF="@containersConf@"
export CONTAINERS_STORAGE_CONF="@storageConf@"

exec podman "$@"
