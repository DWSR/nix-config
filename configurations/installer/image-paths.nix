# Image-build inputs for the dedicated live installer image builder.
#
# Evaluates the selected configurations/installer variant with the Mac-hosted
# builder workarounds, then emits a flat key=value manifest consumed by
# `build-image installer`.
{
  repo ? builtins.toString ./../..,
  system ? "x86_64-linux",
}:

let
  # nixf/static lint does not know the experimental getFlake builtin.
  getFlake = builtins.getAttr "getFlake" builtins;
  flake = getFlake ("path:" + repo);
  inherit (flake.inputs.nixpkgs) lib;

  configName =
    if system == "x86_64-linux" then
      "installer"
    else if system == "aarch64-linux" then
      "installer-aarch64"
    else
      throw "build-image-installer-paths: unsupported system `${system}`";

  guestPkgs = flake.inputs.nixpkgs.legacyPackages.aarch64-linux;
  guestTool = guestPkgs.callPackage ../../flakes/builders/scripts/build-image.nix { };

  c = flake.nixosConfigurations.${configName}.extendModules {
    modules = [
      ({ pkgs, lib, ... }: {
        boot.initrd.systemd.contents."/etc/terminfo/l/linux".source =
          lib.mkForce "${pkgs.ncurses}/share/terminfo/l~nix~case~hack~1/linux";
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

  efiArch = p.stdenv.hostPlatform.efiArch;
  bootEfiFile = if efiArch == "aa64" then "BOOTAA64.EFI" else "BOOTX64.EFI";
  systemdBootFile = "systemd-boot${efiArch}.efi";
  rootPartitionType = if efiArch == "aa64" then "root-arm64" else "root-x86-64";

  closureInfo = (p.closureInfo { rootPaths = [ c.config.system.build.toplevel ]; }).outPath;

  tools = {
    guest = "${guestTool}";
    e2fsprogs = "${guestPkgs.e2fsprogs.bin}";
    utilLinux = "${guestPkgs.util-linux.bin}";
    dosfstools = "${guestPkgs.dosfstools}";
    mtools = "${guestPkgs.mtools}";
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
        "kernel=${c.config.boot.kernelPackages.kernel.outPath}/${c.config.system.boot.loader.kernelFile}"
        "version=${c.config.system.nixos.label}"
        "kernelParams=${lib.concatStringsSep " " c.config.boot.kernelParams}"
        "system=${system}"
        "efiArch=${efiArch}"
        "bootEfiFile=${bootEfiFile}"
        "systemdBootFile=${systemdBootFile}"
        "rootPartitionType=${rootPartitionType}"
        "closureInfo=${closureInfo}"
        "stub=${c.config.systemd.package}/lib/systemd/boot/efi/linux${efiArch}.efi.stub"
        "systemdBoot=${c.config.systemd.package}/lib/systemd/boot/efi/${systemdBootFile}"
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
    guestTool
    guestPkgs.e2fsprogs.bin
    guestPkgs.util-linux.bin
    guestPkgs.dosfstools
    guestPkgs.mtools
    guestPkgs.systemd
    guestPkgs.systemdUkify
    guestPkgs.sbsigntool
    guestPkgs.zstd
    guestPkgs.coreutils
    guestPkgs.nix
  ];
in
{
  paths = guestPkgs.runCommand "build-image-installer-paths.txt" { buildInputs = builtPaths; } ''
    cat > "$out" <<'MANIFEST'
    ${manifest}
    MANIFEST
  '';
}
