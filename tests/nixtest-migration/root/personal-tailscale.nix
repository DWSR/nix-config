# Root-owned personal Tailscale Nixtest cases (spec nixtest-root-contracts,
# task 2.4; Requirements 1.1-1.4, 3.1-3.3, 4.1, 4.2, 4.4, 5.1-5.4).
#
# The subject is the actual personal Home Manager configuration
# `darwinConfigurations."Brandons-MacBook-Pro".config.home-manager.users.brandonmcnama`
# reached through the same common imports the legacy Node suite evaluates. The
# root projection only witnesses the flake host presence. No activation, live
# service command, or secret value is read.
{
  lib,
  root,
  personal,
  ...
}:
let
  inherit (lib)
    concatStringsSep
    filter
    optional
    toLower
    ;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  word = pattern: "(^|[^[:alnum:]_])${pattern}([^[:alnum:]_]|$)";

  inherit (personal) home;
  serve = home.tailscaleServe;

  tailscaleActivationNames = filter (
    name: builtins.match ".*tailscale.*" name != null || builtins.match ".*Tailscale.*" name != null
  ) (builtins.attrNames home.activation);

  tailscaleActivationText = concatStringsSep "\n" (
    map (name: home.activation.${name}.data or "") tailscaleActivationNames
  );

  lowerActivationText = toLower tailscaleActivationText;

  activationTextViolations =
    optional (search (word "serve") lowerActivationText) "serve"
    ++ optional (search "--(http|https|tcp|tls-terminated-tcp)=" lowerActivationText) "serve-flag"
    ++ optional (search "localhost|127\\.0\\.0\\.1" lowerActivationText) "loopback-target"
    ++ optional (search (word "(login|auth|authorize|authorization)") lowerActivationText) "login-auth"
    ++ optional (search (word "acl") lowerActivationText) "acl"
    ++ optional (search (word "(cert|certificate)") lowerActivationText) "certificate"
    ++ optional (search (word "device") lowerActivationText) "device";
in
{
  suites."root/personal-tailscale".tests = [
    {
      name = "helper evaluates the repository root personal host";
      type = "unit";
      expected = {
        hasDarwinConfigurations = true;
        hasPersonalHost = true;
      };
      actual = {
        hasDarwinConfigurations = root ? darwinConfigurations;
        hasPersonalHost = root.darwinConfigurations ? "Brandons-MacBook-Pro";
      };
    }
    {
      name = "personal host receives dormant Tailscale Serve namespace through common imports";
      type = "unit";
      expected = {
        enable = false;
        cliPath = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
        entries = { };
        renderedCommands = [ ];
        tailscaleActivationNames = [ ];
        activationTextViolations = [ ];
      };
      actual = {
        inherit (serve) enable cliPath entries;
        renderedCommands = serve._renderedCommands;
        inherit tailscaleActivationNames activationTextViolations;
      };
    }
  ];
}
