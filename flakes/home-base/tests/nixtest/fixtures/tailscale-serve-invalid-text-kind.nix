{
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
}
