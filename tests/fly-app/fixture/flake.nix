{
  inputs.repoSource = {
    url = "path:../../..";
    flake = false;
  };

  outputs =
    args:
    let
      nixpkgs = args.nixpkgs or null;
      repo = args.repo or null;
      repoSource = args.repoSource or null;
      rootSource = if repoSource != null then repoSource else ../../..;
      lockInputs = import (rootSource + "/flakes/fly/tests/consumer/lock-inputs.nix");
      rootLock = lockInputs { lockPath = rootSource + "/flake.lock"; };
      areaSource = rootSource + "/flakes/fly";
      areaLock = lockInputs { lockPath = areaSource + "/flake.lock"; };
      resolvedNixpkgs = if nixpkgs != null then nixpkgs else rootLock.flake "nixpkgs";
      resolvedRepo =
        if repo != null then
          repo
        else
          let
            flyOutputs = (import (areaSource + "/flake.nix")).outputs {
              self = flyOutputs;
              nixpkgs = areaLock.flake "nixpkgs";
              nix-snapshotter = areaLock.flake "nix-snapshotter";
              sops-nix = areaLock.flake "sops-nix";
            };
          in
          {
            outPath = rootSource;
            inherit (flyOutputs) lib packages;
            inputs = {
              nix-snapshotter = rootLock.flake "nix-snapshotter";
            };
          };
      inherit (resolvedNixpkgs) lib;
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
      ];
      imageSystem = "aarch64-linux";
      # Derivation-backed images stay aarch64-linux artifacts even when the
      # deploy host is Darwin. The Linux package set carries the pinned
      # snapshotter overlay; the Darwin package set supplies the native
      # launcher and specification writer.
      imagePkgs = import resolvedNixpkgs {
        system = imageSystem;
        overlays = [ resolvedRepo.inputs.nix-snapshotter.overlays.default ];
      };
      imageFixture = resolvedRepo.lib.mkFlyAppImage {
        pkgs = imagePkgs;
        nixSnapshotter = imagePkgs.nix-snapshotter;
        name = "fly-app-fixture-image";
        contents = [ imagePkgs.pkgsStatic.busybox ];
        config = {
          Cmd = [
            "/bin/sh"
            "-c"
            "echo fly-app-fixture"
          ];
          WorkingDir = "/";
        };
      };
      appModules = {
        alpha = {
          flyApp.name = "fly-alpha";
          flyApp.settings = {
            primary_region = "ord";
          };
          flyApp.sops = {
            defaultSopsFile = ./secrets/fly/fly-alpha.yaml;
            secrets.DATABASE_URL.key = "database-url";
          };
        };
        beta = {
          flyApp.name = "fly-beta";
          flyApp.settings = {
            primary_region = "sjc";
          };
        };
      };
      expected = [
        {
          attr = "deploy-alpha";
          name = "fly-alpha";
          settings.primary_region = "ord";
          sops = {
            defaultSopsFile = "${./secrets/fly/fly-alpha.yaml}";
            secrets.DATABASE_URL = "database-url";
          };
        }
        {
          attr = "deploy-beta";
          name = "fly-beta";
          settings.primary_region = "sjc";
        }
      ];
      perSystem =
        system:
        let
          pkgs = import resolvedNixpkgs { inherit system; };
          declarationPkgs = import resolvedNixpkgs { system = imageSystem; };
          inherit (pkgs) writeShellScript;
          # The stub keeps the generator's selected-spec success path callable
          # without Fly credentials or network access.
          deployScript = writeShellScript "fly-app-deploy-fixture" ''
            if [ "$#" -ne 2 ] || [ "$1" != "--spec" ]; then
              echo "expected fixed --spec argument" >&2
              exit 64
            fi
            ${pkgs.python3}/bin/python3 - "$2" <<'PY'
            import json
            import sys

            with open(sys.argv[1], encoding="utf-8") as spec_file:
                print(json.load(spec_file)["name"])
            PY
          '';
          deployProgram = pkgs.runCommand "fly-app-deploy-fixture" { } ''
            mkdir -p "$out/bin"
            ln -s "${deployScript}" "$out/bin/fly-app-deploy"
          '';
          deployPackage = resolvedRepo.packages.${system}.fly-app-deploy;
          mkGenerator =
            modules: program:
            resolvedRepo.lib.mkFlyApps {
              inherit lib;
              pkgs = declarationPkgs;
              deployPkgs = pkgs;
              appModules = modules;
              deployProgram = program;
            };
          apps = mkGenerator appModules deployPackage;
          derivedApp = {
            flyApp.name = "fly-derived-image";
            flyApp.machines.web.image.derivation = imageFixture.image;
          };
          derivedApps = mkGenerator { derived = derivedApp; } deployPackage;
          derivedProgram = derivedApps.deploy-derived.program;
          imageCheck =
            pkgs.runCommand "fly-app-image-fixture"
              {
                nativeBuildInputs = [ pkgs.python3 ];
              }
              ''
                python3 - ${derivedProgram} ${imageFixture.image} <<'PY'
                import json
                import pathlib
                import re
                import sys
                import tarfile

                program_path, image_path = sys.argv[1:]
                program = pathlib.Path(program_path).read_text(encoding="utf-8")
                match = re.search(r'--spec "([^"]+)"', program)
                if match is None:
                    raise SystemExit("derived deploy program does not pass --spec")
                spec = json.loads(pathlib.Path(match.group(1)).read_text(encoding="utf-8"))
                derivation = spec["machines"]["web"]["image"].get("derivation")
                if derivation != image_path:
                    raise SystemExit(
                        "derived spec does not retain the snapshotter archive: "
                        + repr(derivation)
                    )

                with tarfile.open(image_path, "r:") as archive:
                    index = json.load(archive.extractfile("index.json"))
                    descriptors = index.get("manifests", [])
                    if len(descriptors) != 1:
                        raise SystemExit(
                            "expected one OCI manifest, found {}".format(len(descriptors))
                        )
                    manifest_path = "blobs/sha256/" + descriptors[0]["digest"].split(":", 1)[1]
                    manifest = json.load(archive.extractfile(manifest_path))
                    config_path = "blobs/sha256/" + manifest["config"]["digest"].split(":", 1)[1]
                    image_config = json.load(archive.extractfile(config_path))
                    if len(manifest.get("layers", [])) < 2:
                        raise SystemExit("derived archive lacks the imported base and snapshotter layers")

                if image_config.get("architecture") != "arm64":
                    raise SystemExit(
                        "derived archive is not arm64: "
                        + repr(image_config.get("architecture"))
                    )
                if image_config.get("os") != "linux":
                    raise SystemExit(
                        "derived archive is not linux: " + repr(image_config.get("os"))
                    )
                print("derived snapshotter archive is linux/arm64")
                PY
                touch "$out"
              '';
        in
        {
          inherit apps;

          checks = {
            fly-app-generator = (import "${resolvedRepo.outPath}/flakes/fly/tests/consumer/assertions.nix") {
              inherit
                lib
                pkgs
                appModules
                expected
                deployPackage
                ;
              deployPkgs = pkgs;
              mkFlyApps = resolvedRepo.lib.mkFlyApps;
              flyAppModule = resolvedRepo.lib.flyAppModule;
              mkFlyAppImage = resolvedRepo.lib.mkFlyAppImage;
              stubDeployProgram = deployProgram;
            };

            fly-app-image-fixture = imageCheck;
          };

          packages = {
            fly-app-image = imageFixture.image;
          };
        };
    in
    {
      apps = lib.genAttrs systems (system: (perSystem system).apps);
      checks = lib.genAttrs systems (system: (perSystem system).checks);
      packages = lib.genAttrs systems (system: (perSystem system).packages);
    };
}
