{ lib, pkgs, ... }:
{
  programs.nixvim = {
    plugins.img-clip.enable = true;
    extraPackages = lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.pngpaste ];
  };
}
