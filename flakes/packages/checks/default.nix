# Lightweight shared-package fixture. Evaluates the stable set with the
# package overlays and asserts the overrides' metadata and provenance without
# building a host or any package.
{
  lib,
  nixpkgs,
  nixpkgs-unstable,
  overlays,
  system,
}:
let
  stable = import nixpkgs {
    inherit system;
    config.allowUnfree = true;
  };

  pkgs = import nixpkgs {
    inherit system;
    config.allowUnfree = true;
    overlays = [
      overlays.fixed-packages
      overlays.unstable-packages
      overlays.tailscale
    ];
  };

  unstableBase = import nixpkgs-unstable {
    inherit system;
    config.allowUnfree = true;
  };

  darwinPkgs = import nixpkgs {
    system = "aarch64-darwin";
    config.allowUnfree = true;
    overlays = [
      overlays.fixed-packages
      overlays.unstable-packages
      overlays.tailscale
    ];
  };

  darwinUnstableBase = import nixpkgs-unstable {
    system = "aarch64-darwin";
    config.allowUnfree = true;
  };

  expectedTailscaleSource = pkgs.fetchFromGitHub {
    owner = "tailscale";
    repo = "tailscale";
    tag = "v1.104.7";
    hash = "sha256-6bCZpWZY4IYF5Vz/a65naqAa83IIPvmk2yuqet317n8=";
  };

  # `mas` only exists on aarch64-darwin.
  supportsMas = system == "aarch64-darwin";
in
assert lib.assertMsg (
  builtins.attrNames overlays == [
    "fixed-packages"
    "tailscale"
    "unstable-packages"
  ]
) "packages: overlay surface must stay exactly fixed-packages, unstable-packages, and tailscale";
assert lib.assertMsg (
  pkgs.tailscale.version == "1.104.7"
) "packages: tailscale must stay pinned to 1.104.7, got ${pkgs.tailscale.version}";
assert lib.assertMsg (
  pkgs.tailscale.src.drvPath == expectedTailscaleSource.drvPath
) "packages: tailscale must keep the v1.104.7 source hash";
assert lib.assertMsg (
  pkgs.direnv.doCheck == false
) "packages: fixed-packages must disable the direnv check (nixpkgs#507531)";
assert lib.assertMsg (
  stable.direnv.doCheck == true
) "packages: the direnv override must not leak into the unoverlaid stable set";
assert lib.assertMsg
  (builtins.elem "test_stdio_client_bad_path" pkgs.python3Packages.mcp.disabledTests)
  "packages: fixed-packages must keep the mcp stdio flake disabled";
assert lib.assertMsg
  (builtins.elem "test_notification_triggering" pkgs.python3Packages.a2a-sdk.disabledTests)
  "packages: fixed-packages must keep the a2a-sdk notification tests disabled";
assert lib.assertMsg
  (builtins.elem "test_h2_timeout_during_request" pkgs.python3Packages.httpcore2.disabledTests)
  "packages: fixed-packages must keep the httpcore2 10ms cancellation-timing tests disabled";
assert lib.assertMsg
  (builtins.elem "test_h2_timeout_during_response" pkgs.python3Packages.httpcore2.disabledTests)
  "packages: fixed-packages must keep the httpcore2 10ms cancellation-timing tests disabled";
assert lib.assertMsg (
  !pkgs.stdenv.hostPlatform.isDarwin
  || builtins.elem "test_add_non_recursive" pkgs.python3Packages.watchfiles.disabledTests
) "packages: fixed-packages must keep the watchfiles FSEvents flake disabled on Darwin";
assert lib.assertMsg (builtins.hasAttr "unstable" pkgs)
  "packages: unstable-packages must expose pkgs.unstable";
assert lib.assertMsg (
  pkgs.unstable.gh-stack.version == "0.1.1"
) "packages: unstable-packages must keep the gh-stack 0.1.1 pin";
assert lib.assertMsg (
  pkgs.unstable.graphite-cli.dontFixup == true
) "packages: unstable-packages must keep the graphite-cli Darwin fixup override";
assert lib.assertMsg (pkgs.unstable.python3Packages.openai.doCheck == false)
  "packages: unstable-packages must disable the openai test suite (GC unraisable warning on Python 3.14)";
assert lib.assertMsg (lib.all
  (test: builtins.elem test pkgs.unstable.python3Packages.httpcore2.disabledTests)
  [
    "test_connection_pool_timeout_during_request"
    "test_connection_pool_timeout_during_response"
    "test_connection_pool_cancellation_during_waiting_for_connection"
    "test_h11_timeout_during_request"
    "test_h11_timeout_during_response"
    "test_h2_timeout_during_handshake"
    "test_h2_timeout_during_request"
    "test_h2_timeout_during_response"
  ]
) "packages: unstable-packages must keep the httpcore2 10ms cancellation-timing tests disabled";
assert lib.assertMsg (
  !supportsMas || pkgs.mas.drvPath == unstableBase.mas.drvPath
) "packages: fixed-packages must re-export mas from the same nixpkgs-unstable pin";

assert lib.assertMsg (
  darwinPkgs.mas.drvPath == darwinUnstableBase.mas.drvPath
) "packages: the Linux metadata check must preserve the aarch64-darwin mas re-export identity";
assert lib.assertMsg (
  darwinPkgs.unstable.gh-stack.version == "0.1.1"
) "packages: the Linux metadata check must preserve the aarch64-darwin gh-stack 0.1.1 pin";
assert lib.assertMsg (
  darwinPkgs.unstable.graphite-cli.dontFixup == true
) "packages: the Linux metadata check must preserve the aarch64-darwin graphite-cli fixup override";
assert lib.assertMsg (
  darwinPkgs.unstable.python3Packages.openai.doCheck == false
) "packages: the Linux metadata check must preserve the aarch64-darwin openai check disable";
pkgs.runCommand "packages-overlay-metadata-${system}"
  {
    tailscaleVersion = pkgs.tailscale.version;
    tailscaleSource = pkgs.tailscale.src.drvPath;
    direnvCheckDisabled = lib.boolToString (pkgs.direnv.doCheck == false);
    unstableGhStack = pkgs.unstable.gh-stack.version;
    masVersion = lib.optionalString supportsMas pkgs.mas.version;
    darwinGhStack = darwinPkgs.unstable.gh-stack.version;
    darwinGraphiteFixup = lib.boolToString (darwinPkgs.unstable.graphite-cli.dontFixup == true);
    darwinMasVersion = darwinPkgs.mas.version;
    passedSystems = system;
  }
  ''
    test "$tailscaleVersion" = "1.104.7"
    test "$direnvCheckDisabled" = "true"
    test "$darwinGhStack" = "0.1.1"
    test "$darwinGraphiteFixup" = "true"
    test -n "$darwinMasVersion"
    test -n "$passedSystems"
    touch $out
  ''
