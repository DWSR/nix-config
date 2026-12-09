{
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
}
