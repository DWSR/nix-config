{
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
}
