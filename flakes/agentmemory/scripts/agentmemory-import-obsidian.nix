{
  makeWrapper,
  runCommand,
  agentmemory-tools,
  coreutils,
  lib,
  nodejs_22,
  obsidian-importer-deps,
  bearerReference,
  restEndpoint,
  keychainPath ? null,
  ...
}:
runCommand "agentmemory-import-obsidian"
  {
    nativeBuildInputs = [ makeWrapper ];
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${agentmemory-tools}/bin/agentmemory-tools "$out/bin/agentmemory-import-obsidian" \
      --add-flags import-obsidian \
      --prefix PATH : ${coreutils}/bin \
      --set-default AGENTMEMORY_IMPORT_NODE ${lib.escapeShellArg "${nodejs_22}/bin/node"} \
      --set-default AGENTMEMORY_IMPORT_TS ${lib.escapeShellArg "${./agentmemory-import-obsidian.ts}"} \
      --set-default AGENTMEMORY_IMPORT_NODE_PATH ${lib.escapeShellArg "${obsidian-importer-deps}/lib/node_modules"} \
      --set-default AGENTMEMORY_IMPORT_REST_ENDPOINT ${lib.escapeShellArg restEndpoint} \
      --set-default AGENTMEMORY_IMPORT_BEARER_REFERENCE ${lib.escapeShellArg bearerReference} \
      ${lib.optionalString (
        keychainPath != null
      ) "--set-default AGENTMEMORY_IMPORT_KEYCHAIN_PATH ${lib.escapeShellArg (toString keychainPath)}"}
  ''
