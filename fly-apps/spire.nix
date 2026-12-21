{
  pkgs,
  ...
}:
let
  serverConfigFile = pkgs.writeTextFile {
    name = "mc-spire-server-conf";
    destination = "/bin/mc-spire-server.conf";
    text = builtins.readFile ./spire-server.conf;
  };

  entrypoint = pkgs.writeTextFile {
    name = "mc-spire-entrypoint";
    destination = "/bin/mc-spire-entrypoint";
    executable = true;
    text = builtins.readFile ./spire-entrypoint.sh;
  };

  # SPIRE main at deaca607 carries the hybrid PQC algorithm support. Its
  # go.mod requires Go >= 1.27.5, so build this package with an overridden
  # toolchain while leaving the rest of nixpkgs on 1.27.4.
  go_1_27_5 = pkgs.go_1_27.overrideAttrs (_old: {
    version = "1.27.5";
    src = pkgs.fetchurl {
      url = "https://go.dev/dl/go1.27.5.src.tar.gz";
      hash = "sha256-cri6xmlmaxpycG8HA7q/iTbzFhg6/UzcR5rbKlmzR3k=";
    };
  });

  spirePackage =
    (pkgs.spire.override {
      buildGoModule = pkgs.buildGoModule.override { go = go_1_27_5; };
    }).overrideAttrs
      (_old: {
        version = "1.17.0-unstable-2026-12-20";
        src = pkgs.fetchFromGitHub {
          owner = "spiffe";
          repo = "spire";
          rev = "deaca607eafe26b6d303438bf504829003320a84";
          hash = "sha256-BdLC8gjpGSiEpQbVZ+O0PwNzOh5YzydOdRQiT9sBFhk=";
        };
        vendorHash = "sha256-T75V3lZRLnN1bSoS6JtuH0U12Vkl4sHZwfmZRTBrPqY=";
      });

  spireServer = spirePackage.server;

  spireImage = (import ../flakes/fly/lib/fly-app-image.nix) {
    inherit pkgs;
    nixSnapshotter = pkgs.nix-snapshotter;
    name = "mc-spire";
    contents = [
      pkgs.pkgsStatic.busybox
      spireServer
      serverConfigFile
      entrypoint
    ];
    config = {
      Cmd = [ "/bin/mc-spire-entrypoint" ];
      WorkingDir = "/";
    };
  };

  # Raw TCP pass-through keeps SPIRE's own TLS/mTLS intact:
  #   443  -> 8081  SPIRE Server API (agents, public and private)
  #   8443 -> 8443  SPIFFE bundle endpoint (https_spiffe)
  # Private 6PN reaches the same listeners on mc-spire.internal. Public raw
  # TCP services need a dedicated Fly IPv4 address allocated by the operator.
  services = [
    {
      internal_port = 8081;
      protocol = "tcp";
      auto_start_machines = true;
      auto_stop_machines = "off";
      processes = [ "app" ];
      ports = [ { port = 443; } ];
    }
    {
      internal_port = 8443;
      protocol = "tcp";
      auto_start_machines = true;
      auto_stop_machines = "off";
      processes = [ "app" ];
      ports = [ { port = 8443; } ];
    }
  ];

  machineServices = [
    {
      internal_port = 8081;
      protocol = "tcp";
      autostart = true;
      autostop = false;
      ports = [ { port = 443; } ];
    }
    {
      internal_port = 8443;
      protocol = "tcp";
      autostart = true;
      autostop = false;
      ports = [ { port = 8443; } ];
    }
  ];
in
{
  flyApp = {
    name = "mc-spire";

    settings = {
      primary_region = "yyz";
      kill_signal = "SIGTERM";
      kill_timeout = 30;

      deploy.strategy = "rolling";
      inherit services;

      mounts = [
        {
          source = "spire_data";
          destination = "/var/lib/spire/server";
          initial_size = "1gb";
          snapshot_retention = 14;
        }
      ];

      vm = [
        {
          memory = "512";
          cpu_kind = "shared";
          cpus = 1;
          processes = [ "app" ];
        }
      ];
    };

    machines.app = {
      config = {
        env = {
          FLY_PROCESS_GROUP = "app";
          PRIMARY_REGION = "yyz";
        };

        guest = {
          cpu_kind = "shared";
          cpus = 1;
          memory_mb = 512;
        };

        metadata.fly_process_group = "app";

        mounts = [
          {
            volume = "spire_data";
            path = "/var/lib/spire/server";
          }
        ];

        services = machineServices;

        restart = {
          policy = "on-failure";
          max_retries = 10;
        };

        stop_config = {
          signal = "SIGTERM";
          timeout = "30s";
        };
      };

      image.derivation = spireImage.image;
    };
  };
}
