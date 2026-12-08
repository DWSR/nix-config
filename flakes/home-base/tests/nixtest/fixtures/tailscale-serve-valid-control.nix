{
  home.tailscaleServe.enable = true;
  home.tailscaleServe.cliPath = "/opt/tailscale/bin/tailscale";
  home.tailscaleServe.entries.web = {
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
