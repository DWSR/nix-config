{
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
}
