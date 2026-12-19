{
  pkgs,
  ...
}:
let
  containerboot = pkgs.tailscale.overrideAttrs (old: {
    pname = "tailscale-containerboot";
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

  routerImage = (import ../flakes/fly/lib/fly-app-image.nix) {
    inherit pkgs;
    nixSnapshotter = pkgs.nix-snapshotter;
    name = "mc-tailscale-router";
    pathsToLink = [
      "/bin"
      "/etc"
    ];
    extraCommands = ''
      mkdir -p tmp run var
      ln -sfn ../run var/run
      mkdir -p etc
      printf 'nameserver fdaa::3\n' > etc/resolv.conf
    '';
    contents = [
      pkgs.tailscale
      containerboot
      flyOidcWrapper
      pkgs.cacert
      pkgs.pkgsStatic.busybox
    ];
    config = {
      Cmd = [
        "/bin/fly-oidc-wrapper"
        "TS_ID_TOKEN"
        "/bin/containerboot"
      ];
      Env = [
        "PATH=/bin:/usr/bin:/sbin:/usr/sbin"
        "SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-certificates.crt"
      ];
      WorkingDir = "/";
    };
  };

  exec = [
    "/bin/fly-oidc-wrapper"
    "TS_ID_TOKEN"
    "/bin/containerboot"
  ];

  env = {
    PATH = "/bin:/usr/bin:/sbin:/usr/sbin";
    SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-certificates.crt";
    PORT = "41641";
    TS_CLIENT_ID = "kEB3jBP9Cg11CNTRL?ephemeral=true&preauthorized=true";
    TS_ENABLE_HEALTH_CHECK = "true";
    TS_ENABLE_METRICS = "true";
    TS_EXPERIMENTAL_ENABLE_FORWARDING_OPTIMIZATIONS = "true";
    TS_EXTRA_ARGS = "--advertise-tags=tag:flyio,tag:exit-node --advertise-exit-node";
    TS_ROUTES = "fdaa:a:7d38:0:1::/80";
    TS_USERSPACE = "false";
  };
in
{
  flyApp = {
    name = "mc-tailscale-router";

    settings = {
      primary_region = "yyz";
      kill_signal = "SIGINT";
      kill_timeout = 10;

      deploy.strategy = "rolling";

      inherit env;

      experimental.exec = exec;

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
      config = {
        env = env // {
          FLY_PROCESS_GROUP = "app";
          PRIMARY_REGION = "yyz";
        };

        init.exec = exec;

        guest = {
          cpu_kind = "shared";
          cpus = 2;
          memory_mb = 512;
        };

        metadata.fly_process_group = "app";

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

      image.derivation = routerImage.image;
    };
  };
}
