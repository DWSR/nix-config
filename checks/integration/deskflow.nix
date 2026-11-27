# Root Deskflow host-wiring check. `mkDeskflowHostWiring` consumes the actual
# deployed personal host configuration explicitly; `flake.nix` forces only the
# disabled `home.deskflow.enable` bit, so the enabled server path is covered
# without a host switch. The renderer fixtures never reach this path.
{ pkgs }:
let
  inherit (pkgs) lib;
  modalSuppressionLines = [
    "enableUpdateCheck=false"
    "closeReminder=false"
    "showGenericClientFailureDialog=false"
    "shownFirstConnectedMessage=true"
    "shownServerFirstStartMessage=true"
  ];
in
{
  mkDeskflowHostWiring =
    {
      hostName,
      personalHost,
      expectedRole,
    }:
    let
      hm = personalHost.home-manager.users.brandonmcnama;
      cfg = hm.home.deskflow;
      settings = hm.home.file."Library/Deskflow/Deskflow.conf".text;
      missingModalSuppressionLines = lib.filter (line: !lib.hasInfix line settings) modalSuppressionLines;
    in
    assert lib.assertMsg cfg.enable
      "deskflow host-wiring: ${hostName} must have home.deskflow.enable=true (Req 6.1).";
    assert lib.assertMsg (cfg.role == expectedRole)
      "deskflow host-wiring: ${hostName} home.deskflow.role must be \"${expectedRole}\", got \"${toString cfg.role}\" (Req 6.1).";
    assert lib.assertMsg (lib.hasInfix "tlsEnabled=true" settings)
      "deskflow host-wiring: ${hostName} rendered Deskflow.conf must contain tlsEnabled=true (Req 7.1).";
    assert lib.assertMsg (lib.hasInfix "port=24800" settings)
      "deskflow host-wiring: ${hostName} rendered Deskflow.conf must contain port=24800 (Req 7.1).";
    assert lib.assertMsg (missingModalSuppressionLines == [ ])
      "deskflow host-wiring: ${hostName} Deskflow.conf must contain all modal-suppression lines; missing [ ${lib.concatStringsSep ", " missingModalSuppressionLines} ].";
    let
      layout = hm.home.file."Library/Deskflow/deskflow-server.conf".text;
    in
    assert lib.assertMsg (lib.hasInfix "coreMode=2" settings)
      "deskflow host-wiring: ${hostName} Deskflow.conf must contain coreMode=2 (server mode, Req 7.1).";
    assert lib.assertMsg (lib.hasInfix "keySize=4096" settings)
      "deskflow host-wiring: ${hostName} Deskflow.conf must contain keySize=4096 (Req 8.2).";
    assert lib.assertMsg (lib.hasInfix "certificate=" settings)
      "deskflow host-wiring: ${hostName} Deskflow.conf must pin a certificate path (Req 8.1).";
    assert lib.assertMsg (lib.hasInfix "Brandons-MacBook-Pro.local" layout)
      "deskflow host-wiring: ${hostName} deskflow-server.conf must define the personal screen (Req 4.3).";
    pkgs.runCommand "deskflow-host-wiring"
      {
        hostReport = "${hostName}: enable=true role=\"${expectedRole}\"; coreMode=2, tlsEnabled=true, port=24800, keySize=4096, cert pinned; personal layout present";
      }
      ''
        printf '%s\n' "$hostReport" > $out
      '';
}
