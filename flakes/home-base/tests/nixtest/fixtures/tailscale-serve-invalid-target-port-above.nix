{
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
}
