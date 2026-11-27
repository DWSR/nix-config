# Shared Deskflow renderer fixtures. Plain data (takes no `lib`), so
# `import ./fixtures.nix` yields the attrset directly.
#
# `client` is a fully-resolved base snapshot: every field render.nix reads, so
# the derived fixtures override only what they exercise. `externalConfigFile`
# is a neutral placeholder path (not a real host path) to satisfy the
# no-hardcoded-/Users pre-commit hook. `server` adds two ordered screens plus
# one rightward link, so the layout exercises `section: screens`/`section:
# links`. `trusted` carries a public personal-host cert SHA-256 and `invalid`
# a malformed fingerprint that must abort evaluation.
let
  client = {
    enable = true;
    role = "client";
    computerName = null;
    port = 24800;
    tls = {
      enable = true;
      checkFingerprints = true;
      certificateFile = null;
      keySize = 2048;
      trustedFingerprints = [ ];
    };
    log = {
      level = "INFO";
      toFile = false;
      file = null;
    };
    gui = {
      startCoreWithGui = true;
      closeToTray = true;
      autoHide = false;
      enableUpdateCheck = false;
      closeReminder = false;
      showGenericClientFailureDialog = false;
      shownFirstConnectedMessage = true;
      shownServerFirstStartMessage = true;
    };
    client = {
      remoteHost = "myserver";
      invertScroll = {
        x = false;
        y = false;
      };
      scrollScale = {
        x = 1.0;
        y = 1.0;
      };
      languageSync = true;
    };
    server = {
      externalConfigFile = "/home/x/Library/Deskflow/deskflow-server.conf";
      screens = [ ];
      aliases = { };
      links = [ ];
      options = { };
    };
  };

  server = client // {
    role = "server";
    server = client.server // {
      screens = [
        { name = "deskhub"; }
        { name = "laptop"; }
      ];
      links = [
        {
          from = "deskhub";
          direction = "right";
          to = "laptop";
          fromRange = null;
          toRange = null;
        }
      ];
    };
  };

  trustedFingerprint = "4a9f1514fc4bf5af3dec2f62b272fa84188e4d6554c53146a98fe761d7cf2701";

  modalSuppressionLines = [
    "enableUpdateCheck=false"
    "closeReminder=false"
    "showGenericClientFailureDialog=false"
    "shownFirstConnectedMessage=true"
    "shownServerFirstStartMessage=true"
  ];
in
{
  inherit
    client
    modalSuppressionLines
    server
    trustedFingerprint
    ;
  trusted = client // {
    tls = client.tls // {
      trustedFingerprints = [ trustedFingerprint ];
    };
  };
  invalid = client // {
    tls = client.tls // {
      trustedFingerprints = [ "nothex" ];
    };
  };
}
