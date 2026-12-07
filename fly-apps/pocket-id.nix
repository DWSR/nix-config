{
  flyApp = {
    name = "mc-pocket-id";

    settings = {
      primary_region = "yyz";
      kill_signal = "SIGTERM";
      kill_timeout = 30;

      mounts = [
        {
          source = "pocket_id_data";
          destination = "/app/data";
          initial_size = "1gb";
          snapshot_retention = 14;
        }
      ];

      services = [
        {
          internal_port = 1411;
          protocol = "tcp";
          auto_start_machines = true;
          auto_stop_machines = "stop";
          processes = [ "app" ];

          ports = [
            {
              port = 80;
              handlers = [ "http" ];
              force_https = true;
            }
            {
              port = 443;
              handlers = [
                "tls"
                "http"
              ];
              tls_options = {
                alpn = [ "http/1.1" ];
                versions = [
                  "TLSv1.2"
                  "TLSv1.3"
                ];
              };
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
          memory = "256";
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
          APP_URL = "https://auth.mcnama.family";
          HOST = "0.0.0.0";
          PORT = "1411";
          DB_CONNECTION_STRING = "/app/data/pocket-id.db";
          TRUSTED_PLATFORM = "Fly-Client-IP";
        };

        guest = {
          cpu_kind = "shared";
          cpus = 1;
          memory_mb = 256;
        };

        metadata.fly_process_group = "app";

        mounts = [
          {
            volume = "pocket_id_data";
            path = "/app/data";
          }
        ];

        restart = {
          policy = "on-failure";
          max_retries = 10;
        };

        stop_config = {
          signal = "SIGTERM";
          timeout = "30s";
        };

        services = [
          {
            internal_port = 1411;
            protocol = "tcp";
            autostart = true;
            autostop = true;
            force_instance_key = null;

            ports = [
              {
                port = 80;
                handlers = [ "http" ];
                force_https = true;
              }
              {
                port = 443;
                handlers = [
                  "tls"
                  "http"
                ];
                tls_options = {
                  alpn = [ "http/1.1" ];
                  versions = [
                    "TLSv1.2"
                    "TLSv1.3"
                  ];
                };
              }
            ];

            concurrency = {
              type = "connections";
              hard_limit = 100;
              soft_limit = 75;
            };
          }
        ];
      };

      image.existingImage = "ghcr.io/pocket-id/pocket-id:v2.19.3-distroless@sha256:6a0045a89b80fa6624c091786e7be132a4dde880ca64727a6b019c056b091982";
    };
  };
}
