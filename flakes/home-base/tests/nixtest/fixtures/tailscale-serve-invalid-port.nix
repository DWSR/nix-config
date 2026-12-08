{
  home.tailscaleServe.entries.badPort = {
    listen = {
      protocol = "https";
      port = 0;
    };
    target = {
      kind = "url";
      url = "http://localhost:3000";
    };
  };
}
