{
  lib,
  makeWrapper,
  openssl,
  rustPlatform,
}:
rustPlatform.buildRustPackage {
  pname = "sysupdate-rsync-ingress";
  version = "0.1.0";
  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];
  nativeCheckInputs = [ openssl ];
  doCheck = true;

  postFixup = ''
    wrapProgram $out/bin/sysupdate-rsync-ingress \
      --prefix PATH : ${lib.makeBinPath [ openssl ]}
  '';

  meta.description = "CLI entry point for sysupdate rsync ingress";
}
