{
  makeWrapper,
  runCommand,
  agentmemory-tools,
  coreutils,
  curl,
  lib,
  bearerReference,
  keychainPath,
  restPort,
  ...
}:
runCommand "agentmemory-reap-sessions"
  {
    nativeBuildInputs = [ makeWrapper ];
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${agentmemory-tools}/bin/agentmemory-tools "$out/bin/agentmemory-reap-sessions" \
      --add-flags reap-sessions \
      --prefix PATH : ${coreutils}/bin:${curl}/bin \
      --set-default AGENTMEMORY_REAPER_URL ${lib.escapeShellArg "http://127.0.0.1:${toString restPort}"} \
      --set-default AGENTMEMORY_REAPER_KEYCHAIN_PATH ${lib.escapeShellArg (toString keychainPath)} \
      --set-default AGENTMEMORY_REAPER_BEARER_REFERENCE ${lib.escapeShellArg bearerReference}
  ''
