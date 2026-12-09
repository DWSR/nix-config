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
  nonEmptyMatch = pattern: text: builtins.match ".*${pattern}.*" text != null;

  activationConfig = homeManager.lib.homeManagerConfiguration {
    inherit pkgs;
    modules = [
      modulePath
      baseModule
      (_: {
        home.tailscaleServe.enable = true;
        home.tailscaleServe.cliPath = cliPath;
        home.tailscaleServe.entries = {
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
        };
      })
    ];
  };

  activation = activationConfig.config.home.activation.tailscaleServe;
  activationScript = activation.data;

  activationActual = {
    inherit (activation) after before;
    containsCliEnvironment = lib.hasInfix "TAILSCALE_BE_CLI=1" activationScript;
    containsMissingCliPath = lib.hasInfix "Missing Tailscale CLI path: /opt/tailscale/bin/tailscale" activationScript;
    containsDatabaseFailure = lib.hasInfix "Failed to apply Tailscale Serve entry: database" activationScript;
    containsWebFailure = lib.hasInfix "Failed to apply Tailscale Serve entry: web" activationScript;
    matchesTcpServeArgv = nonEmptyMatch "run .*serve .*--bg .*--yes .*'?--tcp=15432'?.*5432" activationScript;
    matchesHttpsServeArgv = nonEmptyMatch "run .*serve .*--bg .*--yes .*'?--https=443'?.*'?--set-path=/app'?.*http://localhost:3000" activationScript;
    excludesTailscaled = !(lib.hasInfix "tailscaled" activationScript);
    excludesServeReset = builtins.match ".*serve[[:space:]]+reset.*" activationScript == null;
    excludesFunnel = builtins.match ".*[fF][uU][nN][nN][eE][lL].*" activationScript == null;
    excludesAuthentication =
      builtins.match ".*(^|[^[:alnum:]_])(login|auth|authorize|authorization)([^[:alnum:]_]|$).*" (
        lib.toLower activationScript
      ) == null;
    excludesCleanup = builtins.match ".*(unmanaged|cleanup|clear).*" activationScript == null;
  };

  activationExpected = {
    after = [ "writeBoundary" ];
    before = [ ];
    containsCliEnvironment = true;
    containsMissingCliPath = true;
    containsDatabaseFailure = true;
    containsWebFailure = true;
    matchesTcpServeArgv = true;
    matchesHttpsServeArgv = true;
    excludesTailscaled = true;
    excludesServeReset = true;
    excludesFunnel = true;
    excludesAuthentication = true;
    excludesCleanup = true;
  };

  mkConfig =
    extraModules:
    homeManager.lib.homeManagerConfiguration {
      inherit pkgs;
      modules = [
        modulePath
        baseModule
      ]
      ++ extraModules;
    };

  validControl =
    builtins.tryEval
      (mkConfig [
        (_: {
          home.tailscaleServe.enable = true;
          home.tailscaleServe.cliPath = cliPath;
          home.tailscaleServe.entries = validEntries;
        })
      ]).config.home.tailscaleServe.entries;

  rejectionCase = name: extraModules: force: {
    inherit name;
    type = "assertions";
    assertions = {
      "the invalid fixture is rejected" =
        !(builtins.tryEval (force (mkConfig extraModules).config)).success;
      "the valid control fixture still evaluates" = validControl.success;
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
    {
      name = "standalone Tailscale Serve module renders activation convergence for declared entries";
      type = "unit";
      expected = activationExpected;
      actual = activationActual;
    }
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (funnel/public exposure shape)"
      [
        (_: {
          home.tailscaleServe.entries.publicWeb = {
            public = true;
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
      ]
      (config: config.home.tailscaleServe.entries.publicWeb)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (file target kind)"
      [
        (_: {
          home.tailscaleServe.entries.fileServer = {
            listen = {
              protocol = "https";
              port = 443;
            };
            target = {
              kind = "file";
              path = "/tmp/index.html";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.fileServer.target)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (directory target kind)"
      [
        (_: {
          home.tailscaleServe.entries.dirServer = {
            listen = {
              protocol = "https";
              port = 443;
            };
            target = {
              kind = "directory";
              path = "/tmp/site";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.dirServer.target)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (static text target kind)"
      [
        (_: {
          home.tailscaleServe.entries.textServer = {
            listen = {
              protocol = "https";
              port = 443;
            };
            target = {
              kind = "text";
              text = "hello";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.textServer.target)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (non-local URL target)"
      [
        (_: {
          home.tailscaleServe.entries.remote = {
            listen = {
              protocol = "https";
              port = 443;
            };
            target = {
              kind = "url";
              url = "https://example.com:8443";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.remote.target.url)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (listener port above range)"
      [
        (_: {
          home.tailscaleServe.entries.badPort = {
            listen = {
              protocol = "https";
              port = 65536;
            };
            target = {
              kind = "url";
              url = "http://localhost:3000";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.badPort.listen.port)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (target port below range)"
      [
        (_: {
          home.tailscaleServe.entries.badTargetPort = {
            listen = {
              protocol = "tcp";
              port = 15432;
            };
            target = {
              kind = "port";
              port = 0;
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.badTargetPort.target.port)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (target port above range)"
      [
        (_: {
          home.tailscaleServe.entries.badTargetPort = {
            listen = {
              protocol = "tcp";
              port = 15432;
            };
            target = {
              kind = "port";
              port = 65536;
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.badTargetPort.target.port)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (TCP listener path)"
      [
        (_: {
          home.tailscaleServe.entries.tcpPath = {
            listen = {
              protocol = "tcp";
              port = 15432;
              path = "/db";
            };
            target = {
              kind = "port";
              port = 5432;
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.tcpPath.listen)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (TLS-terminated TCP listener path)"
      [
        (_: {
          home.tailscaleServe.entries.tlsPath = {
            listen = {
              protocol = "tls-terminated-tcp";
              port = 9443;
              path = "/raw";
            };
            target = {
              kind = "url";
              url = "tcp://localhost:9899";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.tlsPath.listen)
    )
    (rejectionCase
      "standalone Tailscale Serve module rejects unsupported exposure declarations (URL target port above range)"
      [
        (_: {
          home.tailscaleServe.entries.badUrlPort = {
            listen = {
              protocol = "https";
              port = 443;
            };
            target = {
              kind = "url";
              url = "http://localhost:65536";
            };
          };
        })
      ]
      (config: config.home.tailscaleServe.entries.badUrlPort.target.url)
    )
  ];
}
