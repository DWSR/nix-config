# The reconciler runs on the deploy host and pins both external executables at build time.
{
  pkgs,
  flyctl ? pkgs.flyctl,
  sopsInstallSecrets ? null,
}:
let
  inherit (pkgs) lib;
  sopsProgram =
    if sopsInstallSecrets == null then "" else "${sopsInstallSecrets}/bin/sops-install-secrets";
in
pkgs.rustPlatform.buildRustPackage {
  pname = "fly-app-reconcile";
  version = "0.1.0";
  src = ./fly-app-reconcile-rust;
  cargoLock.lockFile = ./fly-app-reconcile-rust/Cargo.lock;
  FLY_RECONCILE_FLYCTL = "${flyctl}/bin/flyctl";
  FLY_RECONCILE_SOPS_INSTALL_SECRETS = sopsProgram;
  preBuild = ''
    test -x "$FLY_RECONCILE_FLYCTL"
    ${lib.optionalString (sopsInstallSecrets != null) ''test -x "$FLY_RECONCILE_SOPS_INSTALL_SECRETS"''}
  '';
  doCheck = true;
}
