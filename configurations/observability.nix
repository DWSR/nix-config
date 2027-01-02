# Shared observability for the physical NixOS hosts: local Prometheus exporters
# scraped by the OTel collector and exported to Grafana Cloud over OTLP.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.prometheus.exporters;

  # systemd owns the loopback listener, so the exporter starts on the first
  # scrape instead of staying resident between scrapes.
  socket = name: {
    wantedBy = [ "sockets.target" ];
    listenStreams = [ "${cfg.${name}.listenAddress}:${toString cfg.${name}.port}" ];
  };
  # Exporter self-metrics; the same set --web.disable-exporter-metrics drops.
  dropExporterSelfMetrics = [
    {
      source_labels = [ "__name__" ];
      regex = "^(go_|process_|promhttp_).*";
      action = "drop";
    }
  ];
  socketActivatedService = name: execStart: {
    wantedBy = lib.mkForce [ ];
    requires = [ "prometheus-${name}-exporter.socket" ];
    after = [ "prometheus-${name}-exporter.socket" ];
    serviceConfig.ExecStart = lib.mkForce execStart;
  };
in
{
  services.prometheus.exporters.node = {
    enable = true;
    listenAddress = "127.0.0.1";
  };
  services.prometheus.exporters.systemd = {
    enable = true;
    listenAddress = "127.0.0.1";
  };
  # node, systemd, and smartctl export through exporter-toolkit, which supports
  # --web.systemd-socket. process-exporter builds web.FlagConfig by hand without
  # that flag, so it keeps listening on its own port.
  systemd.sockets = {
    prometheus-node-exporter = socket "node";
    prometheus-systemd-exporter = socket "systemd";
    prometheus-smartctl-exporter = socket "smartctl";
  };
  systemd.services = {
    prometheus-node-exporter = socketActivatedService "node" (
      lib.concatStringsSep " " (
        [
          "${pkgs.prometheus-node-exporter}/bin/node_exporter"
          "--web.systemd-socket"
          "--web.disable-exporter-metrics"
        ]
        ++ map (x: "--collector.${x}") cfg.node.enabledCollectors
        ++ map (x: "--no-collector.${x}") cfg.node.disabledCollectors
        ++ cfg.node.extraFlags
      )
    );
    prometheus-systemd-exporter = socketActivatedService "systemd" (
      lib.concatStringsSep " " (
        [
          "${pkgs.prometheus-systemd-exporter}/bin/systemd_exporter"
          "--web.systemd-socket"
          "--web.disable-exporter-metrics"
        ]
        ++ cfg.systemd.extraFlags
      )
    );
    prometheus-smartctl-exporter = socketActivatedService "smartctl" (
      lib.concatStringsSep " " (
        [
          "${pkgs.prometheus-smartctl-exporter}/bin/smartctl_exporter"
          "--web.systemd-socket"
          "--smartctl.interval=${cfg.smartctl.maxInterval}"
        ]
        ++ map (device: "--smartctl.device=${device}") cfg.smartctl.devices
        ++ cfg.smartctl.extraFlags
      )
    );
  };
  services.prometheus.exporters.smartctl = {
    enable = true;
    listenAddress = "127.0.0.1";
  };
  services.prometheus.exporters.process = {
    enable = true;
    listenAddress = "127.0.0.1";
    settings.process_names = [
      {
        name = "nix-daemon";
        comm = [ "nix-daemon" ];
      }
      {
        name = "sshd";
        comm = [ "sshd" ];
      }
      {
        name = "tailscaled";
        comm = [ "tailscaled" ];
      }
    ];
  };

  # Restart the collector when the Grafana credentials are rotated.
  sops.secrets.grafana-cloud-otel-username.restartUnits = [ "opentelemetry-collector.service" ];
  sops.secrets.grafana-cloud-otel-password.restartUnits = [ "opentelemetry-collector.service" ];

  # Scrape the local Prometheus exporters and journald, forwarding both
  # metrics and logs to the Grafana Cloud OTLP gateway. The persistent sending
  # queue keeps batches on the encrypted /var state partition across reboots
  # and network/Tailscale outages. systemd copies the root-only SOPS files
  # into the collector's private credential directory at service start.
  services.opentelemetry-collector = {
    enable = true;
    package = pkgs.opentelemetry-collector-contrib;
    settings = {
      extensions = {
        file_storage = {
          directory = "/var/lib/opentelemetry-collector/storage";
          create_directory = true;
        };
        "basic_auth/grafana".client_auth = {
          username_file = "\${env:CREDENTIALS_DIRECTORY}/grafana-username";
          password_file = "\${env:CREDENTIALS_DIRECTORY}/grafana-password";
        };
      };
      receivers = {
        prometheus.config.scrape_configs = [
          {
            job_name = "node";
            scrape_interval = "30s";
            metric_relabel_configs = dropExporterSelfMetrics;
            static_configs = [ { targets = [ "127.0.0.1:9100" ]; } ];
          }
          {
            job_name = "systemd";
            scrape_interval = "30s";
            metric_relabel_configs = dropExporterSelfMetrics;
            static_configs = [ { targets = [ "127.0.0.1:9558" ]; } ];
          }
          {
            job_name = "smartctl";
            scrape_interval = "30s";
            metric_relabel_configs = dropExporterSelfMetrics;
            static_configs = [ { targets = [ "127.0.0.1:9633" ]; } ];
          }
          {
            job_name = "process";
            scrape_interval = "30s";
            metric_relabel_configs = dropExporterSelfMetrics;
            static_configs = [ { targets = [ "127.0.0.1:9256" ]; } ];
          }
        ];
        journald = {
          start_at = "end";
        };
      };
      processors = {
        resource_detection = {
          detectors = [ "system" ];
          system = {
            hostname_sources = [ "os" ];
            resource_attributes = {
              "os.type" = {
                enabled = false;
              };
            };
          };
        };
        batch = {
          send_batch_size = 1024;
          timeout = "10s";
        };
      };
      exporters.otlp_http = {
        endpoint = "https://otlp-gateway-prod-ca-east-0.grafana.net/otlp";
        auth.authenticator = "basic_auth/grafana";
        retry_on_failure = {
          enabled = true;
          max_elapsed_time = "0s";
        };
        sending_queue = {
          enabled = true;
          queue_size = 10000;
          storage = "file_storage";
        };
      };
      service = {
        extensions = [
          "file_storage"
          "basic_auth/grafana"
        ];
        pipelines.metrics = {
          receivers = [ "prometheus" ];
          processors = [
            "resource_detection"
            "batch"
          ];
          exporters = [ "otlp_http" ];
        };
        pipelines.logs = {
          receivers = [ "journald" ];
          processors = [
            "resource_detection"
            "batch"
          ];
          exporters = [ "otlp_http" ];
        };
      };
    };
  };
  systemd.services.opentelemetry-collector = {
    # Wait for DHCP/DNS so the first OTLP export does not hit
    # systemd-resolved before it has an upstream (SERVFAIL -> "server misbehaving").
    after = [
      "sops-install-secrets.service"
      "network-online.target"
    ];
    wants = [ "network-online.target" ];
    requires = [ "sops-install-secrets.service" ];
    serviceConfig = {
      LoadCredential = [
        "grafana-username:${config.sops.secrets.grafana-cloud-otel-username.path}"
        "grafana-password:${config.sops.secrets.grafana-cloud-otel-password.path}"
      ];
      StateDirectoryMode = "0700";
      UMask = "0077";
      # Hardening: the collector only needs loopback/outbound TCP and its
      # state directory, so drop capabilities, devices, namespaces, and most
      # system calls while keeping the persistent queue writable.
      CapabilityBoundingSet = [ "" ];
      LockPersonality = true;
      MemoryDenyWriteExecute = true;
      PrivateDevices = true;
      PrivateTmp = true;
      ProtectClock = true;
      ProtectControlGroups = true;
      ProtectHome = true;
      ProtectHostname = true;
      ProtectKernelLogs = true;
      ProtectKernelModules = true;
      ProtectKernelTunables = true;
      ProtectProc = "invisible";
      ProtectSystem = lib.mkForce "strict";
      RemoveIPC = true;
      RestrictAddressFamilies = [
        "AF_INET"
        "AF_INET6"
        "AF_UNIX"
      ];
      RestrictNamespaces = true;
      RestrictRealtime = true;
      RestrictSUIDSGID = true;
      SystemCallArchitectures = "native";
      # OBI/cilium-ebpf's package init probes bpf() even when OBI is not
      # configured; return EPERM instead of letting seccomp kill with SIGSYS.
      SystemCallErrorNumber = "EPERM";
      SystemCallFilter = [
        "@system-service"
        "~@privileged"
      ];
    };
  };
}
