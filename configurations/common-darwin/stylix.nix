{ pkgs, ... }:
{
  # Stylix system core: the single system-level block that defines the Nord
  # scheme and the Monaspace monospace font for both hosts. `autoEnable = false`
  # means no program is themed implicitly; each target is enabled explicitly in
  # `home-manager/common/stylix.nix` (later tasks). serif/sansSerif/emoji are
  # intentionally left at Stylix defaults.
  stylix = {
    enable = true;
    autoEnable = false;
    polarity = "dark";
    base16Scheme = "${pkgs.base16-schemes}/share/themes/nord.yaml";

    fonts.monospace = {
      package = pkgs.nerd-fonts.monaspace;
      name = "MonaspiceNe Nerd Font Mono";
    };

    # Terminal font size. Ghostty's Stylix target multiplies this by 4/3 on
    # darwin, so 10.875 -> exactly 14.5 (slightly larger than the previous
    # manual 14.0). A size whose 4/3 scaling is an exact float avoids Nix's
    # "Imprecise conversion from float to string" evaluation warning.
    fonts.sizes.terminal = 10.875;

    # Install the fonts backing `stylix.fonts.*` via nix-darwin's
    # `fonts.packages`. This replaces the manual `fonts.packages` list in
    # `default.nix`; Stylix now owns provisioning of the Monaspace nerd font.
    targets.font-packages.enable = true;
  };
}
