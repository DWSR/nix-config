# Raspberry Pi bootloader EEPROM and secure-boot tooling.
#
# nixpkgs installs only rpi-eeprom-config/update/digest and does not include
# the upstream secure-boot helper scripts. Extend the package so the live
# environment can sign Pi boot images/configs, convert bootloader keys, and
# manage device OTP keys.
{
  lib,
  coreutils,
  gawk,
  gnugrep,
  gnused,
  libraspberrypi,
  openssl,
  python3,
  raspberrypi-eeprom,
}:
let
  pythonWithCrypto = python3.withPackages (ps: [ ps.pycryptodomex ]);
  base = raspberrypi-eeprom.override { python3 = pythonWithCrypto; };
in
base.overrideAttrs (old: {
  installPhase = (old.installPhase or "") + ''
    install -m755 \
      tools/rpi-sign-bootcode \
      tools/rpi-bootloader-key-convert \
      tools/rpi-otp-private-key \
      "$out/bin"
  '';
  fixupPhase = (old.fixupPhase or "") + ''
    wrapProgram "$out/bin/rpi-eeprom-digest" \
      --prefix PATH : ${
        lib.makeBinPath [
          coreutils
          gawk
          openssl
        ]
      }
    wrapProgram "$out/bin/rpi-otp-private-key" \
      --prefix PATH : ${
        lib.makeBinPath [
          coreutils
          gawk
          gnugrep
          gnused
          libraspberrypi
        ]
      }
  '';
})
