{
  lib,
  makeWrapper,
  openssl,
  rustPlatform,
  zstd,
}:
rustPlatform.buildRustPackage {
  pname = "sysupdate-rsync-ingress";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];
  nativeCheckInputs = [
    openssl
    zstd
  ];
  doCheck = true;

  postFixup = ''
    wrapProgram $out/bin/sysupdate-rsync-ingress \
      --prefix PATH : ${
        lib.makeBinPath [
          openssl
          zstd
        ]
      }
  '';

  meta.description = "CLI entry point for sysupdate rsync ingress";
}
