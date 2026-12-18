{
  pkgs,
  nixpkgs,
  ...
}:
let
  inherit (pkgs) lib;

  fixture = import ../../checks/lib/sandbox-fixture.nix { inherit pkgs nixpkgs; };
  inherit (fixture) subject;
in
{
  suites."fabro-vm/sandbox-loader".tests = [
    {
      name = "sandbox artifacts bind the image, digest, smoke, verify, and systemd scripts";
      type = "assertions";
      assertions = {
        "the loader unit wires the loader script" =
          lib.hasInfix subject.scripts.loader subject.loader.execStart;
        "the keeper unit wires the keeper script" =
          lib.hasInfix subject.scripts.keeper subject.keeper.execStart;
        "the reconciler unit wires the reconciler script" =
          lib.hasInfix subject.scripts.reconciler subject.reconciler.execStart;
        "the smoke package is installed" = lib.elem "fabro-sandbox-smoke" subject.systemPackageNames;
        "the verify package is installed" = lib.elem "fabro-sandbox-verify" subject.systemPackageNames;
        "the archive targets the guest system" = subject.image.archiveSystem == "aarch64-linux";
        "the archive is a tarball" = lib.hasSuffix ".tar" subject.image.archiveOutPath;
        "the artifact image is the configured archive" =
          subject.artifacts.imageDrvPath == subject.image.archiveDrvPath;
        "the artifact digest is the configured digest" =
          subject.artifacts.digestDrvPath == subject.image.digestDrvPath;
        "the artifact smoke is the packaged smoke script" =
          subject.artifacts.smokeName == "fabro-sandbox-smoke";
        "the artifact identity matches the image and digest" =
          subject.artifacts.identity.image && subject.artifacts.identity.digest;
      };
    }
  ];
}
