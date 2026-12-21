{
  makeWrapper,
  runCommand,
  agentmemory-tools,
  coreutils,
  curl,
  lsof,
  lib,
  bearerReference,
  dataDir,
  enginePort,
  iiiRevision,
  keychainPath,
  logDir,
  restPort,
  sourceRevision,
  streamPort,
  viewerPort,
  ...
}:
runCommand "agentmemory-status"
  {
    nativeBuildInputs = [ makeWrapper ];
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${agentmemory-tools}/bin/agentmemory-tools "$out/bin/agentmemory-status" \
      --add-flags status \
      --prefix PATH : ${coreutils}/bin:${curl}/bin:${lsof}/bin \
      --set-default AGENTMEMORY_STATUS_DATA_DIR ${lib.escapeShellArg (toString dataDir)} \
      --set-default AGENTMEMORY_STATUS_LOG_FILE ${lib.escapeShellArg "${toString logDir}/agentmemory.error.log"} \
      --set-default AGENTMEMORY_STATUS_SOURCE_REVISION ${lib.escapeShellArg sourceRevision} \
      --set-default AGENTMEMORY_STATUS_III_REVISION ${lib.escapeShellArg iiiRevision} \
      --set-default AGENTMEMORY_STATUS_REST_PORT ${lib.escapeShellArg (toString restPort)} \
      --set-default AGENTMEMORY_STATUS_STREAM_PORT ${lib.escapeShellArg (toString streamPort)} \
      --set-default AGENTMEMORY_STATUS_VIEWER_PORT ${lib.escapeShellArg (toString viewerPort)} \
      --set-default AGENTMEMORY_STATUS_ENGINE_PORT ${lib.escapeShellArg (toString enginePort)} \
      --set-default AGENTMEMORY_STATUS_KEYCHAIN_PATH ${lib.escapeShellArg (toString keychainPath)} \
      --set-default AGENTMEMORY_STATUS_BEARER_REFERENCE ${lib.escapeShellArg bearerReference}
  ''
