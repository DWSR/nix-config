# Image-build inputs for the hephaestus artifact builder.
#
# Evaluates the host configuration with the two workarounds needed for the
# Mac-hosted nix-darwin Linux builder (case-hacked terminfo path and a no-op
# aggregateModules postBuild), then emits a flat key=value manifest consumed by
# `build-image <host>`. Every listed path is a build input so `nix build ... paths`
# realizes the full closure before the guest VM starts. Image labels use the
# NixOS release and a numeric nanosecond timestamp so systemd-sysupdate sorts
# them after legacy labels; short n_/v_ partition labels keep the GPT limit.
{
  repo ? builtins.toString ./../..,
  host ? "hephaestus",
  buildTimestamp,
  sourceCommit,
}:

let
  # nixf/static lint does not know the experimental getFlake builtin.
  getFlake = builtins.getAttr "getFlake" builtins;
  flake = getFlake ("path:" + repo);
  inherit (flake.inputs.nixpkgs) lib;

  guestPkgs = flake.inputs.nixpkgs.legacyPackages.aarch64-linux;
  guestTool = guestPkgs.callPackage ../../flakes/builders/scripts/build-image.nix { };
  imageVersion = "${flake.nixosConfigurations.${host}.config.system.nixos.release}.${buildTimestamp}";

  c = flake.nixosConfigurations.${host}.extendModules {
    modules = [
      ({ pkgs, lib, ... }: {
        boot.initrd.systemd.contents."/etc/terminfo/l/linux".source =
          lib.mkForce "${pkgs.ncurses}/share/terminfo/l~nix~case~hack~1/linux";
        system.nixos.label = lib.mkForce imageVersion;
        system.configurationRevision = lib.mkForce sourceCommit;
        system.nixos.extraOSReleaseArgs.IMAGE_SOURCE_COMMIT = sourceCommit;
        nixpkgs.overlays = [
          (_final: prev: {
            aggregateModules =
              modules:
              (prev.aggregateModules modules).overrideAttrs (_: {
                postBuild = "";
              });
          })
        ];
      })
    ];
  };
  p = c.pkgs;

  closureInfo = (p.closureInfo { rootPaths = [ c.config.system.build.toplevel ]; }).outPath;

  tools = {
    guest = "${guestTool}";
    openssl = "${guestPkgs.openssl.bin}";
    e2fsprogs = "${guestPkgs.e2fsprogs.bin}";
    utilLinux = "${guestPkgs.util-linux.bin}";
    dosfstools = "${guestPkgs.dosfstools}";
    mtools = "${guestPkgs.mtools}";
    cryptsetup = "${guestPkgs.cryptsetup.bin}";
    systemd = "${guestPkgs.systemd}";
    ukify = "${guestPkgs.systemdUkify}";
    sbsigntool = "${guestPkgs.sbsigntool}";
    zstd = "${guestPkgs.zstd}";
    coreutils = "${guestPkgs.coreutils}";
    nix = "${guestPkgs.nix}";
  };

  manifest =
    lib.concatStringsSep "\n" (
      [
        "toplevel=${c.config.system.build.toplevel.outPath}"
        "initrd=${c.config.system.build.initialRamdisk.outPath}/initrd"
        "kernel=${c.config.boot.kernelPackages.kernel.outPath}/bzImage"
        "version=${c.config.system.nixos.label}"
        "sourceCommit=${sourceCommit}"
        "usrbinenv=${c.config.environment.usrbinenv}"
        "kernelParams=${lib.concatStringsSep " " c.config.boot.kernelParams}"
        "closureInfo=${closureInfo}"
        "stub=${c.config.systemd.package}/lib/systemd/boot/efi/linuxx64.efi.stub"
        "systemdBoot=${c.config.systemd.package}/lib/systemd/boot/efi/systemd-bootx64.efi"
        "repartDefs=${c.config.environment.etc."repart.d".source}"
      ]
      ++ lib.mapAttrsToList (k: v: "${k}=${v}") tools
    )
    + "\n";

  builtPaths = [
    c.config.system.build.toplevel
    c.config.system.build.initialRamdisk
    c.config.boot.kernelPackages.kernel
    c.config.systemd.package
    closureInfo
    c.config.environment.etc."repart.d".source
    guestTool
    guestPkgs.openssl.bin
    guestPkgs.e2fsprogs.bin
    guestPkgs.util-linux.bin
    guestPkgs.dosfstools
    guestPkgs.mtools
    guestPkgs.cryptsetup.bin
    guestPkgs.systemd
    guestPkgs.systemdUkify
    guestPkgs.sbsigntool
    guestPkgs.zstd
    guestPkgs.coreutils
    guestPkgs.nix
  ];
in
assert builtins.stringLength "v_${imageVersion}" <= 36;
assert builtins.stringLength buildTimestamp == 19;
assert builtins.match "[0-9]+\\.[0-9]+\\.[0-9]+" imageVersion != null;
assert builtins.match "[0-9a-f]+" sourceCommit != null;
assert c.config.system.configurationRevision == sourceCommit;
assert c.config.system.nixos.extraOSReleaseArgs.IMAGE_SOURCE_COMMIT == sourceCommit;
{
  paths = guestPkgs.runCommand "build-image-hephaestus-paths.txt" { buildInputs = builtPaths; } ''
    cat > "$out" <<'MANIFEST'
    ${manifest}
    MANIFEST
  '';
}
