# Fast, build-free host validation and a disposable Linux builder boot test.
# The fast suites project only the fields each assertion needs and force the
# real host toplevel drvPath, so a passing run proves the host still evaluates
# without touching a running guest or activating a configuration.
{
  pkgs,
  self,
  inputs,
}:
let
  ntlib = import "${inputs.nixtest}/lib" { inherit pkgs; };
  nixtestPackage = pkgs.callPackage "${inputs.nixtest}/package.nix" { };
  system = pkgs.stdenv.hostPlatform.system;

  mkConfig =
    module:
    ntlib.mkNixtestConfig {
      modules = [ module ];
      args = {
        inherit
          pkgs
          self
          ntlib
          system
          ;
        lib = pkgs.lib;
        nixosLimaModule = inputs.nixos-lima.nixosModules.lima;
      };
    };

  fastConfig = mkConfig ./fast.nix;
  vmConfig = mkConfig ./vm.nix;

  # Emit the normalized suite list as literal JSON. Upstream's exportSuites
  # interpolates JSON into a single-quoted shell echo, which mangles assertion
  # text containing apostrophes.
  testsFile = name: config: pkgs.writeText name (builtins.toJSON config.finalConfig);

  fastTests = testsFile "host-validation-tests.json" fastConfig;
  vmTests = testsFile "host-validation-vm-tests.json" vmConfig;

  mkRunner =
    name: tests:
    pkgs.writeShellApplication {
      inherit name;
      runtimeInputs = [
        nixtestPackage
        pkgs.nix
      ];
      text = ''
        exec ${nixtestPackage}/bin/nixtest --tests=${tests} --no-color "$@"
      '';
    };
in
{
  fast = {
    inherit fastTests;

    app = mkRunner "test-hosts" fastTests;

    # The check runs only unit/assertion cases: no test type here asks Nixtest
    # to invoke `nix build`. The host derivations are evaluated in the JSON
    # projection above, not realised by this derivation.
    check =
      assert fastConfig.finalConfig != [ ];
      pkgs.runCommand "host-validation"
        {
          nativeBuildInputs = [ nixtestPackage ];
        }
        ''
          ${nixtestPackage}/bin/nixtest --tests=${fastTests} --no-color
          touch "$out"
        '';
  };

  vm = {
    inherit vmTests;
    app = mkRunner "test-hosts-vm" vmTests;
  };

  # Parity with scripts/fabro-vm-check-repo.sh: realise the real Fabro guest
  # closure on its native Linux runner. This is deliberately an app, not a
  # check, because Nixtest and shell runners must invoke `nix build` outside
  # the check sandbox.
  fabroClosure = pkgs.writeShellApplication {
    name = "test-hosts-fabro-closure";
    runtimeInputs = [
      pkgs.nix
      pkgs.coreutils
    ];
    text = ''
      exec nix build --no-link --print-out-paths \
        --extra-experimental-features 'nix-command flakes' \
        "${self.outPath}#nixosConfigurations.fabro-vm.config.system.build.toplevel"
    '';
  };
}
