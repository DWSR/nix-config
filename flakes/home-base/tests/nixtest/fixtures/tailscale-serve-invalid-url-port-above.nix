{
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
}
