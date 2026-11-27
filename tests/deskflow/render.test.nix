# Host-free Deskflow renderer proof (`deskflow-render`). Imports the PURE
# renderer with fully-resolved local fixtures and forces the rendered text via
# Nix-level assertMsg gating a trivial runCommand (mirroring the hammerspoon
# checks), so the asserts fire in CI without a host switch (design "Error
# Handling": checks force .text). It never reads a host configuration.
{ pkgs }:
let
  inherit (pkgs) lib;
  fixtures = import ./fixtures.nix;
  renderDeskflow = import ../../home-manager/common/deskflow/render.nix {
    inherit lib;
  };

  clientSettings = (renderDeskflow fixtures.client).settings;
  serverLayout = (renderDeskflow fixtures.server).serverConfig;
  trustOut = (renderDeskflow fixtures.trusted).trustText;

  missingModalSuppressionLines = lib.filter (
    line: !lib.hasInfix line clientSettings
  ) fixtures.modalSuppressionLines;

  # Empty-value guard (Req 7.3): a curated key rendered with no value is a run
  # of non-`=` chars followed by a trailing `=` and nothing else (`key=`).
  # `coreMode=1`, section headers, and blank lines do not match; the filtered
  # list must be empty.
  emptyValueLines = lib.filter (line: builtins.match "[^=]*=" line != null) (
    lib.splitString "\n" clientSettings
  );

  # An invalid fingerprint must abort evaluation (Req 7.4, 8.4). The renderer's
  # assertMsg/throw is caught by tryEval; force trustText to WHNF with seq so
  # the throw actually fires.
  invalidEval = builtins.tryEval (builtins.seq (renderDeskflow fixtures.invalid).trustText null);

  # Forcing this string forces the assert chain (it is passed to the derivation
  # env below), so any regression fails the build.
  report =
    assert lib.assertMsg (lib.hasInfix "coreMode=1" clientSettings)
      "deskflow-render: client settings must contain coreMode=1 (client mode, Req 7.1).";
    assert lib.assertMsg (lib.hasInfix ''remoteHost="myserver"'' clientSettings)
      ''deskflow-render: client settings must contain a quoted remoteHost="myserver" (design deskflow-render bullet).'';
    assert lib.assertMsg (missingModalSuppressionLines == [ ])
      "deskflow-render: client settings must contain all modal-suppression lines; missing [ ${lib.concatStringsSep ", " missingModalSuppressionLines} ].";
    assert lib.assertMsg (lib.hasInfix "section: screens" serverLayout)
      "deskflow-render: server layout must contain 'section: screens' (Req 7.2).";
    assert lib.assertMsg (lib.hasInfix "deskhub" serverLayout)
      "deskflow-render: server layout must name the 'deskhub' screen (Req 7.2).";
    assert lib.assertMsg (lib.hasInfix "laptop" serverLayout)
      "deskflow-render: server layout must name the 'laptop' screen (Req 7.2).";
    assert lib.assertMsg (lib.hasInfix "section: links" serverLayout)
      "deskflow-render: server layout must contain 'section: links' (Req 7.2).";
    assert lib.assertMsg (lib.hasInfix "right = laptop" serverLayout)
      "deskflow-render: server layout must contain the rendered link 'right = laptop' (Req 7.2).";
    assert lib.assertMsg (emptyValueLines == [ ])
      "deskflow-render: client settings contains empty-valued key line(s) [ ${lib.concatStringsSep ", " emptyValueLines} ] (Req 7.3).";
    assert lib.assertMsg (lib.hasInfix "v2:sha256:${fixtures.trustedFingerprint}" trustOut)
      "deskflow-render: trust text must contain the 'v2:sha256:${fixtures.trustedFingerprint}' line (Req 7.4, 8.3).";
    assert lib.assertMsg (
      !invalidEval.success
    ) "deskflow-render: invalid fingerprint fixture should fail evaluation but did not (Req 7.4, 8.4).";
    ''
      deskflow-render fixtures asserted:
        client : coreMode=1 + quoted remoteHost
        modals : update, close, connection-error, first-connected, and first-server-start dialogs suppressed
        server : ordered section: screens (deskhub, laptop) + section: links (right = laptop)
        guard  : no empty-valued curated key lines
        trust  : v2:sha256:<hex> line present
        invalid: malformed fingerprint fixture fails evaluation
    '';
in
pkgs.runCommand "deskflow-render" { inherit report; } ''
  printf '%s\n' "$report" > $out
''
