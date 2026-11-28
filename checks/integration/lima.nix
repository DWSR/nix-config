# Root Lima integration check. `mkLimaVmConfigValidate` consumes the personal
# host's actual rendered `virtualisation.limaVM._configYaml`; `flake.nix` keeps
# the selector name and the aarch64-darwin gate, and CI keeps the dedicated
# non-root `lima-config` lane. `limactl validate` is offline, so no VM or Linux
# builder is needed.
{ pkgs }:
{
  mkLimaVmConfigValidate =
    { limaConfigYaml }:
    assert pkgs.lib.assertMsg (limaConfigYaml != null)
      "lima-vm-config-validate: the personal host's virtualisation.limaVM._configYaml is null (module disabled?).";
    pkgs.runCommand "lima-vm-config-validate"
      {
        configYaml = limaConfigYaml;
        nativeBuildInputs = [
          pkgs.unstable.lima
          pkgs.gnugrep
        ];
      }
      ''
        export HOME=$(mktemp -d)
        export USER=nix
        limactl validate "$configYaml"
        grep -Eq "echo '?fabro'? >/proc/sys/kernel/hostname" "$configYaml"
        grep -Fq 'location: ~/.local/state/fabro' "$configYaml"
        grep -Fq 'mountPoint: /var/lib/fabro' "$configYaml"
        touch $out
      '';
}
