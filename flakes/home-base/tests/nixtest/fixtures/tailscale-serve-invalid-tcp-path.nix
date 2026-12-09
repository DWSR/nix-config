{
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
}
