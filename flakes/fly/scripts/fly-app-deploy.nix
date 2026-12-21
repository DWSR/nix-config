# Rust orchestration for private credentials, image publication, redaction, and
# app reconciliation. Publisher and reconciler paths are fixed at build time.
{
  pkgs,
  publisher,
  reconciler,
}:
pkgs.rustPlatform.buildRustPackage {
  pname = "fly-app-deploy";
  version = "0.1.0";
  src = ./fly-app-deploy-rust;
  cargoLock.lockFile = ./fly-app-deploy-rust/Cargo.lock;
  FLY_APP_PUBLISHER = "${publisher}/bin/fly-app-publish";
  FLY_APP_RECONCILER = "${reconciler}/bin/fly-app-reconcile";
  preBuild = ''
    test -x "$FLY_APP_PUBLISHER"
    test -x "$FLY_APP_RECONCILER"
  '';
  doCheck = true;
}
