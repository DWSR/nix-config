{
  pkgs,
  homeManager,
  ...
}:
let
  inherit (pkgs) lib;

  modulePath = ../../modules/tailscale-serve.nix;

  baseModule = {
    home.username = "tailscale-serve-test";
    home.homeDirectory = "/Users/tailscale-serve-test";
    home.stateVersion = "25.11";
  };

  defaultCliPath = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
  cliPath = "/opt/tailscale/bin/tailscale";

  render =
    extraModules:
    let
      hm = homeManager.lib.homeManagerConfiguration {
        inherit pkgs;
        modules = [
          modulePath
          baseModule
        ]
        ++ extraModules;
      };
      inherit (hm) config;
      activationNames = builtins.filter (
        name: (builtins.match ".*tailscale.*" name) != null || (builtins.match ".*Tailscale.*" name) != null
      ) (builtins.attrNames config.home.activation);
    in
    {
      inherit (config.home.tailscaleServe) enable cliPath entries;
      renderedCommands = config.home.tailscaleServe._renderedCommands;
      tailscaleActivationNames = activationNames;
    };

  validEntries = {
    web = {
      listen = {
        protocol = "https";
        port = 443;
        path = "/app";
      };
      target = {
        kind = "url";
        url = "http://localhost:3000";
      };
    };

    metrics = {
      listen = {
        protocol = "http";
        port = 8080;
      };
      target = {
        kind = "url";
        url = "https://127.0.0.1:8443";
      };
    };

    database = {
      listen = {
        protocol = "tcp";
        port = 15432;
      };
      target = {
        kind = "port";
        port = 5432;
      };
    };

    rawTcp = {
      listen = {
        protocol = "tls-terminated-tcp";
        port = 9443;
      };
      target = {
        kind = "url";
        url = "tcp://localhost:9899";
      };
    };
  };

  valid = render [
    (_: {
      home.tailscaleServe.enable = true;
      home.tailscaleServe.cliPath = cliPath;
      home.tailscaleServe.entries = validEntries;
    })
  ];

  expectedEntries = {
    database = {
      listen = {
        path = null;
        port = 15432;
        protocol = "tcp";
      };
      target = {
        kind = "port";
        port = 5432;
        url = null;
      };
    };
    metrics = {
      listen = {
        path = null;
        port = 8080;
        protocol = "http";
      };
      target = {
        kind = "url";
        port = null;
        url = "https://127.0.0.1:8443";
      };
    };
    rawTcp = {
      listen = {
        path = null;
        port = 9443;
        protocol = "tls-terminated-tcp";
      };
      target = {
        kind = "url";
        port = null;
        url = "tcp://localhost:9899";
      };
    };
    web = {
      listen = {
        path = "/app";
        port = 443;
        protocol = "https";
      };
      target = {
        kind = "url";
        port = null;
        url = "http://localhost:3000";
      };
    };
  };

  expectedCommands = [
    {
      name = "database";
      argv = [
        cliPath
        "serve"
        "--bg"
        "--yes"
        "--tcp=15432"
        "5432"
      ];
    }
    {
      name = "metrics";
      argv = [
        cliPath
        "serve"
        "--bg"
        "--yes"
        "--http=8080"
        "https://127.0.0.1:8443"
      ];
    }
    {
      name = "rawTcp";
      argv = [
        cliPath
        "serve"
        "--bg"
        "--yes"
        "--tls-terminated-tcp=9443"
        "tcp://localhost:9899"
      ];
    }
    {
      name = "web";
      argv = [
        cliPath
        "serve"
        "--bg"
        "--yes"
        "--https=443"
        "--set-path=/app"
        "http://localhost:3000"
      ];
    }
  ];

  renderedArgv = lib.concatMap (command: command.argv) valid.renderedCommands;

  forbiddenArgs = lib.filter (
    arg:
    builtins.elem arg [
      "funnel"
      "reset"
      "tailscaled"
    ]
    || lib.any (prefix: lib.hasPrefix prefix arg) [
      "file:"
      "dir:"
      "text:"
    ]
  ) renderedArgv;

  disabled = render [ (_: { }) ];

  disabledDeclared = render [
    (_: {
      home.tailscaleServe.entries.web = {
        listen = {
          protocol = "https";
          port = 443;
        };
        target = {
          kind = "url";
          url = "http://localhost:3000";
        };
      };
    })
  ];

  enabledEmpty = render [
    (_: {
      home.tailscaleServe.enable = true;
    })
  ];

  dormantExpected = {
    disabled = {
      enable = false;
      cliPath = defaultCliPath;
      entries = { };
      renderedCommands = [ ];
      tailscaleActivationNames = [ ];
    };
    disabledDeclared = {
      enable = false;
      cliPath = defaultCliPath;
      entries = {
        web = {
          listen = {
            path = null;
            port = 443;
            protocol = "https";
          };
          target = {
            kind = "url";
            port = null;
            url = "http://localhost:3000";
          };
        };
      };
      renderedCommands = [ ];
      tailscaleActivationNames = [ ];
    };
    enabledEmpty = {
      enable = true;
      cliPath = defaultCliPath;
      entries = { };
      renderedCommands = [ ];
      tailscaleActivationNames = [ ];
    };
  };
in
{
  suites."home-base/tailscale-serve".tests = [
    {
      name = "standalone Tailscale Serve module normalizes supported local proxy entries";
      type = "unit";
      expected = {
        entries = expectedEntries;
        renderedCommands = expectedCommands;
      };
      actual = {
        inherit (valid) entries renderedCommands;
      };
    }
    {
      name = "standalone Tailscale Serve render excludes funnel, reset, daemon, and non-proxy targets";
      type = "assertions";
      assertions = {
        "rendered argv has no funnel, reset, tailscaled, file:, dir:, or text: arguments" =
          forbiddenArgs == [ ];
      };
    }
    {
      name = "standalone Tailscale Serve module exposes dormant option namespace";
      type = "unit";
      expected = dormantExpected;
      actual = {
        inherit disabled disabledDeclared enabledEmpty;
      };
    }
  ];
}
