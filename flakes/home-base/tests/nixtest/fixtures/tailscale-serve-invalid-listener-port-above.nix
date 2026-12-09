{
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
}
