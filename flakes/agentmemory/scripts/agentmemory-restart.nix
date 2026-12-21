{
  makeWrapper,
  runCommand,
  agentmemory-tools,
  coreutils,
  ...
}:
runCommand "restart-agentmemory"
  {
    nativeBuildInputs = [ makeWrapper ];
  }
  ''
    mkdir -p "$out/bin"
    makeWrapper ${agentmemory-tools}/bin/agentmemory-tools "$out/bin/restart-agentmemory" \
      --add-flags restart \
      --prefix PATH : ${coreutils}/bin
  ''
