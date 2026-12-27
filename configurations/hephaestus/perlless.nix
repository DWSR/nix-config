# Adapted from nixpkgs' nixos/modules/profiles/perlless.nix for hephaestus.
#
# Unlike the upstream profile, this does not enable the /etc overlay or
# userborn: hephaestus keeps /etc as a symlink into the persistent /var
# state partition and manages accounts with systemd-sysusers.
{
  config,
  lib,
  modulesPath,
  pkgs,
  ...
}:
let
  setupEtc = pkgs.callPackage ./setup-etc/package.nix { };
in
{
  imports = [ (modulesPath + "/profiles/minimal.nix") ];

  # Perl remnants not already removed by minimal.nix.
  system.tools.nixos-generate-config.enable = lib.mkDefault false;
  boot.loader.grub.enable = lib.mkDefault false;

  # Fail the build if the system closure contains a Nix store path with
  # "perl" in its name.
  system.forbiddenDependenciesRegexes = [ "perl" ];

  # With the etc overlay disabled, the upstream activation script invokes
  # setup-etc.pl through Perl. Keep /etc activation working without Perl.
  system.activationScripts.etc = lib.mkForce (
    lib.stringAfter [ "users" "groups" "specialfs" ] ''
      echo "setting up /etc..."
      ${lib.getExe setupEtc} ${lib.escapeShellArg "${config.system.build.etc}/etc"}
    ''
  );
}
