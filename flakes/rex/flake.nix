{
  description = "Rex terminal multiplexer: packaged CLI, macOS app bundle, agent skill stub, and the wrapped Home Manager module";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/24fa04fa841017cb27eb4c30b116ab36c6bc399d";

    # The vendor flake: the prebuilt release binary (packages.<system>.rex) and
    # the Home Manager/NixOS modules this area wraps. Root composes this edge as
    # `inputs.rex.follows = "rex"`; keep the standalone pin on the same release
    # so both contexts install the same bytes.
    rex.url = "https://pkgs.superlogical.com/rex/nix/stable.tar.gz";
  };

  outputs =
    {
      self,
      nixpkgs,
      rex,
    }:
    let
      inherit (nixpkgs) lib;

      # Upstream publishes no x86_64-darwin release, so the area declares only
      # the systems it can build on.
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      darwinSystems = [ "aarch64-darwin" ];
      forAllSystems = lib.genAttrs systems;

      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          # Rex is proprietary, so allow its packages and nothing else.
          config.allowUnfreePredicate =
            pkg:
            builtins.elem (lib.getName pkg) [
              "rex"
              "rex-app"
            ];
        };

      # The macOS app ships as a DMG whose version moves independently of the
      # CLI release the flake input pins, so it carries its own pin.
      # Bumps: update `version` and `src.url`, set `hash` to `lib.fakeHash`,
      # rebuild, and paste the reported SRI hash back.
      rexAppVersion = "1.0.0-2275";

      mkRexApp =
        pkgs:
        pkgs.stdenvNoCC.mkDerivation {
          pname = "rex-app";
          version = rexAppVersion;

          src = pkgs.fetchurl {
            url = "https://dl.superlogical.com/public/rex-app/stable/Rex-${rexAppVersion}.dmg";
            hash = "sha256-bDkZ7sG1zKglqY/LvMSTadlmOuCRzz7IHbShTUCkbb0=";
          };

          # `undmg` installs an unpack hook that turns the DMG into a plain
          # directory. The bundle is copied verbatim: macOS only runs the
          # Developer-ID-signed, notarized bytes, so no phase may rewrite them.
          nativeBuildInputs = [ pkgs.undmg ];

          sourceRoot = ".";

          dontConfigure = true;
          dontBuild = true;
          dontFixup = true;
          dontStrip = true;

          installPhase = ''
            runHook preInstall

            mkdir -p "$out/Applications"
            cp -R Rex.app "$out/Applications/"

            runHook postInstall
          '';

          meta = {
            description = "Rex, the multiplexer for all work (macOS app)";
            homepage = "https://superlogical.com";
            license = lib.licenses.unfree;
            sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
            platforms = darwinSystems;
            mainProgram = "Rex";
          };
        };

      # The agent skill is a stub the CLI itself stamps out (`rex skill setup`).
      # Generate it from the pinned binary instead of vendoring it: the stub
      # text, including the `rex-stub` format marker, tracks the CLI release.
      mkRexSkill =
        pkgs: rexPackage:
        pkgs.runCommand "rex-skill-${rexPackage.version}" { } ''
          export HOME=$TMPDIR/home
          mkdir -p "$HOME/.agents"

          ${lib.getExe' rexPackage "rex"} skill setup --agent pi >/dev/null
          install -Dm644 "$HOME/.agents/skills/rex/SKILL.md" "$out/SKILL.md"
        '';
    in
    {
      # Everything the vendor flake publishes for these systems, so a consumer
      # of this area never takes the vendor flake directly.
      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          binary = rex.packages.${system};
        in
        binary
        // {
          rex-skill = mkRexSkill pkgs binary.rex;
        }
        // lib.optionalAttrs (builtins.elem system darwinSystems) {
          rex-app = mkRexApp pkgs;
        }
      );

      # The vendor NixOS module (guest servers), unchanged.
      inherit (rex) nixosModules;

      # The vendor Home Manager module, wrapped so `programs.rex` also delivers
      # the agent skill stub and, on aarch64-darwin, the app bundle.
      homeManagerModules.default = import ./modules/rex.nix { inherit rex self; };
      homeModules.default = self.homeManagerModules.default;

      checks = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          package = self.packages.${system};
          skill = package.rex-skill;
        in
        {
          # The stub is only useful if the CLI it names accepts the command, so
          # run the exact invocation the stub hands the agent. Reading it out of
          # the stub (instead of repeating it here) keeps the check version-proof.
          rex-skill = pkgs.runCommand "rex-skill-check" { nativeBuildInputs = [ package.rex ]; } ''
            skill=${skill}/SKILL.md

            grep -q '^name: rex$' "$skill"
            grep -q '^  rex-stub: ' "$skill"

            invocation=$(sed -n 's/^Run `\(rex __internal skill[^`]*\)`.*/\1/p' "$skill")
            test -n "$invocation"

            $invocation >guide.txt
            test -s guide.txt
            grep -q '# Rex' guide.txt

            touch "$out"
          '';
        }
        // lib.optionalAttrs (builtins.elem system darwinSystems) {
          # Prove the DMG unpacked into a runnable, still-signed bundle: the
          # Mach-O entry point, the Info.plist, and the code-signature records
          # macOS checks before it will run the app.
          rex-app =
            pkgs.runCommand "rex-app-check"
              {
                nativeBuildInputs = [ pkgs.file ];
              }
              ''
                app=${package.rex-app}/Applications/Rex.app

                test -x "$app/Contents/MacOS/Rex"
                test -f "$app/Contents/Info.plist"
                test -f "$app/Contents/_CodeSignature/CodeResources"
                file "$app/Contents/MacOS/Rex" | grep -q 'Mach-O'

                touch "$out"
              '';
        }
      );
    };
}
