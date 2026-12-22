# Publishes derivation-backed Fly images and verifies registry manifests.
{
  pkgs,
  nixSnapshotter ? pkgs.nix-snapshotter,
  skopeo ? pkgs.skopeo,
  publishBackend ? if pkgs.stdenv.hostPlatform.isDarwin then "skopeo" else "nix2container",
  skopeoPolicy ? pkgs.writeText "fly-app-publish-policy.json" (
    builtins.toJSON { default = [ { type = "insecureAcceptAnything"; } ]; }
  ),
  registryHost ? "registry.fly.io",
  registryScheme ? "https",
}:
let
  inherit (pkgs) lib;
in
assert lib.assertMsg (
  publishBackend == "nix2container" || publishBackend == "skopeo"
) "fly-app-publish: publishBackend must be 'nix2container' or 'skopeo'.";
pkgs.rustPlatform.buildRustPackage {
  pname = "fly-app-publish";
  version = "0.1.0";
  src = ./fly-app-publish-rust;
  cargoLock.lockFile = ./fly-app-publish-rust/Cargo.lock;
  FLY_PUBLISH_TRANSPORT = publishBackend;
  FLY_REGISTRY_HOST = registryHost;
  FLY_REGISTRY_SCHEME = registryScheme;
  FLY_NIX2CONTAINER =
    if publishBackend == "nix2container" then
      "${nixSnapshotter}/bin/nix2container"
    else
      "/nonexistent/nix2container";
  FLY_SKOPEO = if publishBackend == "skopeo" then "${skopeo}/bin/skopeo" else "/nonexistent/skopeo";
  FLY_SKOPEO_POLICY = toString skopeoPolicy;
  preBuild = ''
    ${
      if publishBackend == "skopeo" then
        "test -x ${skopeo}/bin/skopeo"
      else
        "test -x ${nixSnapshotter}/bin/nix2container"
    }
  '';
  doCheck = true;
}
