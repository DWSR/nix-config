{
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
}
