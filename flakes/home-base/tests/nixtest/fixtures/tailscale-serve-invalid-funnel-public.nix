{
  home.tailscaleServe.entries.publicWeb = {
    public = true;
    listen = {
      protocol = "https";
      port = 443;
    };
    target = {
      kind = "url";
      url = "http://localhost:3000";
    };
  };
}
