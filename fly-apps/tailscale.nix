{
  pkgs,
  ...
}:
let
  containerboot = pkgs.tailscale.overrideAttrs (old: {
    outputs = [ "out" ];
    subPackages = [ "cmd/containerboot" ];
    tags = [
      "ts_kube"
      "ts_package_container"
    ];
    postInstall = "";
    meta = (old.meta or { }) // {
      description = "Tailscale container entrypoint";
      mainProgram = "containerboot";
    };
  });

  flyOidcWrapper = pkgs.callPackage ../flakes/fly/pkgs/fly-oidc-wrapper { };

  # Keep busybox's swapon/swapoff symlinks out of /bin: Fly's Pilot
  # replace-swapon.sh hook fails when /bin/swapon is a busybox symlink.
  busyboxTools = pkgs.runCommand "mc-tailscale-busybox-tools" { } ''
    mkdir -p $out/bin
    for applet in sh ash cat chmod cp echo env false grep ln ls mkdir modprobe mount mv printf rm sed sleep sysctl test true umount; do
      ln -s ${pkgs.pkgsStatic.busybox}/bin/$applet $out/bin/$applet
    done
  '';

  routerCommand = [
    "/bin/sh"
    "-c"
    ''
      set -e
      printf '1' > /proc/sys/net/ipv4/ip_forward
      printf '1' > /proc/sys/net/ipv6/conf/all/forwarding
      export TS_HOSTNAME="''${FLY_MACHINE_ID:-mc-tailscale}"
      exec /bin/fly-oidc-wrapper TS_ID_TOKEN /bin/containerboot
    ''
  ];

  exporterCommand = [
    "/bin/fly-oidc-wrapper"
    "TS_ID_TOKEN"
    "/bin/tailscale_exporter"
    "serve"
  ];

  sdCommand = [
    "/bin/fly-oidc-wrapper"
    "TS_ID_TOKEN"
    "/bin/tailscalesd"
  ];

  baseEnv = {
    FLY_OIDC_AUDIENCE = "api.tailscale.com/TNHxXpGHN811CNTRL-kiYKqfQeWc11CNTRL";
    PATH = "/bin:/usr/bin:/sbin:/usr/sbin";
    SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-certificates.crt";
    TS_CLIENT_ID = "TNHxXpGHN811CNTRL-kiYKqfQeWc11CNTRL?ephemeral=true&preauthorized=true";
  };

  routerEnv = baseEnv // {
    PORT = "41641";
    TS_ENABLE_HEALTH_CHECK = "true";
    TS_ENABLE_METRICS = "true";
    TS_DEBUG_FIREWALL_MODE = "nftables";
    TS_EXPERIMENTAL_ENABLE_FORWARDING_OPTIMIZATIONS = "true";
    TS_EXTRA_ARGS = "--advertise-tags=tag:flyio,tag:exit-node --advertise-exit-node";
    TS_ROUTES = "fdaa:a:7d38:0:1::/80";
    TS_USERSPACE = "false";
  };

  exporterEnv = baseEnv // {
    TS_EXPORTER_LISTEN = ":9824";
  };

  sdEnv = baseEnv // {
    ADDRESS = ":9242";
  };

  tsidpEnv = baseEnv // {
    FLY_OIDC_AUDIENCE = "api.tailscale.com/TNHxXpGHN811CNTRL-kgmEqfT8PT11CNTRL";
    TS_ADVERTISE_TAGS = "tag:tsidp";
    TS_CLIENT_ID = "TNHxXpGHN811CNTRL-kgmEqfT8PT11CNTRL";
    TS_HOSTNAME = "tsidp";
    TSIDP_ENABLE_STS = "true";
    TSIDP_PORT = "443";
    TS_STATE_DIR = "/var/lib/tsidp";
    TAILSCALE_USE_WIP_CODE = "1";
  };

  tsidpCommand = [
    "/bin/fly-oidc-wrapper"
    "TS_ID_TOKEN"
    "/bin/tsidp"
  ];

  routerImage = (import ../flakes/fly/lib/fly-app-image.nix) {
    inherit pkgs;
    nixSnapshotter = pkgs.nix-snapshotter;
    name = "mc-tailscale";
    pathsToLink = [
      "/bin"
      "/etc"
    ];
    extraCommands = ''
      mkdir -p tmp run var
      ln -sfn ../run var/run
      mkdir -p etc
      chmod u+w etc
      rm -f etc/resolv.conf
      printf 'nameserver fdaa::3\n' > etc/resolv.conf
      printf 'root:x:0:0:root:/root:/bin/sh\n' > etc/passwd
      printf 'root:x:0:\n' > etc/group
    '';
    contents = [
      pkgs.tailscale
      containerboot
      flyOidcWrapper
      pkgs.tailscale_exporter
      pkgs.tailscalesd
      pkgs.cacert
      busyboxTools
    ];
    config = {
      Cmd = routerCommand;
      Env = [
        "PATH=/bin:/usr/bin:/sbin:/usr/sbin"
        "SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-certificates.crt"
      ];
      WorkingDir = "/";
    };
  };

  tsidpImage = (import ../flakes/fly/lib/fly-app-image.nix) {
    inherit pkgs;
    nixSnapshotter = pkgs.nix-snapshotter;
    name = "mc-tailscale-tsidp";
    pathsToLink = [
      "/bin"
      "/etc"
    ];
    extraCommands = ''
      mkdir -p tmp run var/lib/tsidp
      ln -sfn ../run var/run
      mkdir -p etc
      chmod u+w etc
      rm -f etc/resolv.conf
      printf 'nameserver fdaa::3\n' > etc/resolv.conf
      printf 'root:x:0:0:root:/root:/bin/sh\n' > etc/passwd
      printf 'root:x:0:\n' > etc/group
    '';
    contents = [
      pkgs.tsidp
      flyOidcWrapper
      pkgs.cacert
    ];
    config = {
      Cmd = tsidpCommand;
      Env = [
        "PATH=/bin:/usr/bin:/sbin:/usr/sbin"
        "SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-certificates.crt"
      ];
      WorkingDir = "/";
    };
  };
in
{
  flyApp = {
    name = "mc-tailscale";

    settings = {
      primary_region = "fra";
      kill_signal = "SIGINT";
      kill_timeout = 10;

      deploy.strategy = "rolling";

      mounts = [
        {
          source = "tsidp_state";
          destination = "/var/lib/tsidp";
          initial_size = "1gb";
          snapshot_retention = 14;
        }
      ];

      env = routerEnv;

      experimental.exec = routerCommand;

      services = [
        {
          internal_port = 41641;
          protocol = "udp";
          processes = [ "app" ];
          ports = [
            {
              port = 41641;
            }
          ];
          concurrency = {
            type = "connections";
            hard_limit = 100;
            soft_limit = 75;
          };
        }
      ];

      vm = [
        {
          memory = "512";
          cpus = 2;
        }
      ];

      metrics = [
        {
          port = 9002;
          path = "/metrics";
        }
      ];
    };

    machines.app = {
      deployContainer = "tailscale";

      config = {
        env = baseEnv // {
          FLY_PROCESS_GROUP = "app";
          PRIMARY_REGION = "fra";
        };

        guest = {
          cpu_kind = "shared";
          cpus = 2;
          memory_mb = 512;
        };

        metadata.fly_process_group = "app";

        mounts = [
          {
            volume = "tsidp_state";
            path = "/var/lib/tsidp";
          }
        ];

        services = [
          {
            internal_port = 41641;
            protocol = "udp";
            ports = [
              {
                port = 41641;
              }
            ];
            concurrency = {
              type = "connections";
              hard_limit = 100;
              soft_limit = 75;
            };
            force_instance_key = null;
          }
        ];

        metrics = {
          port = 9002;
          path = "/metrics";
        };

        restart = {
          policy = "on-failure";
          max_retries = 10;
        };

        stop_config = {
          signal = "SIGINT";
          timeout = "10s";
        };
      };

      containers.tailscale = {
        config = {
          cmd = routerCommand;
          env = routerEnv;
        };
        image.derivation = routerImage.image;
      };

      containers.tailscale-exporter = {
        config = {
          cmd = exporterCommand;
          env = exporterEnv;
        };
        image.derivation = routerImage.image;
      };

      containers.tailscalesd = {
        config = {
          cmd = sdCommand;
          env = sdEnv;
        };
        image.derivation = routerImage.image;
      };

      containers.tsidp = {
        config = {
          cmd = tsidpCommand;
          env = tsidpEnv;
        };
        image.derivation = tsidpImage.image;
      };
    };
  };
}
