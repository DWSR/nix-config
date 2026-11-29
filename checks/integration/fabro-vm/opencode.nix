# OpenCode web-console assertions for the actual Fabro guest: the
# `systemd.services.opencode` unit, its DynamicUser/StateDirectory and
# PATH/credential wiring, the sops env and signing-key bindings, and the
# deliberate absence of mcpproxy. The function takes the evaluated
# `nixosConfigurations.fabro-vm.config`; `flake.nix` keeps the
# `fabro-vm-guest-eval` selector and composes this family after the project
# family and before the remaining inline sandbox assertions, preserving the
# original assertion order.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
in
[
  (
    # OpenCode v1 web console (flakes/opencode/modules/opencode-web.nix,
    # bound by configurations/fabro-vm/opencode.nix).
    assert lib.assertMsg (
      guest.systemd.services ? opencode
    ) "fabro-vm: systemd.services.opencode must be defined (the web console).";
    assert lib.assertMsg (guest.systemd.services.opencode.serviceConfig.DynamicUser or false
    ) "fabro-vm: the opencode service must run as a DynamicUser.";
    assert lib.assertMsg (builtins.elem "opencode" (
      guest.systemd.services.opencode.serviceConfig.StateDirectory or [ ]
    )) "fabro-vm: the opencode service must own /var/lib/opencode via StateDirectory.";
    assert lib.assertMsg (
      guest.systemd.services.opencode.serviceConfig.EnvironmentFile
      == guest.sops.templates."opencode-env".path
    ) "fabro-vm: the opencode service must consume the sops-rendered env file.";
    assert lib.assertMsg
      (builtins.all
        (name: builtins.any (p: (p.pname or p.name or "") == name) guest.systemd.services.opencode.path)
        [
          "git"
          "gh"
          "nix"
        ]
      )
      "fabro-vm: the opencode service PATH must provide git, gh, and nix (there is no git-mcp on the guest).";
    assert lib.assertMsg
      (lib.hasInfix guest.sops.secrets."opencode-signing-key".path (
        guest.systemd.services.opencode.serviceConfig.LoadCredential or ""
      ))
      "fabro-vm: the opencode service must load the signing key from the sops store as a systemd credential.";
    assert lib.assertMsg
      (
        builtins.hasAttr "opencode-github-token" guest.sops.secrets
        && builtins.hasAttr "opencode-server-password" guest.sops.secrets
        && builtins.hasAttr "opencode-signing-key" guest.sops.secrets
      )
      "fabro-vm: sops.secrets must declare the opencode GitHub token, server password, and signing key.";
    assert lib.assertMsg
      (
        lib.hasInfix ("GITHUB_TOKEN" + "=") guest.sops.templates."opencode-env".content
        && lib.hasInfix ("OPENCODE_SERVER_PASSWORD" + "=") guest.sops.templates."opencode-env".content
        &&
          lib.hasInfix guest.sops.placeholder."opencode-github-token"
            guest.sops.templates."opencode-env".content
        &&
          lib.hasInfix guest.sops.placeholder."opencode-server-password"
            guest.sops.templates."opencode-env".content
      )
      "fabro-vm: the opencode env template must export the GitHub token and server password from the sops store.";
    assert lib.assertMsg (
      guest.sops.templates."opencode-env".restartUnits == [ "opencode.service" ]
    ) "fabro-vm: the opencode env template must restart opencode when the rendered values change.";
    assert lib.assertMsg (
      !(guest.systemd.services ? mcpproxy)
    ) "fabro-vm: no mcpproxy unit in the guest (the gateway is deliberately not installed).";
    assert lib.assertMsg (
      !builtins.any (p: (p.pname or p.name or "") == "mcpproxy-go") guest.environment.systemPackages
    ) "fabro-vm: mcpproxy-go must not be in the guest systemPackages.";
    true
  )
]
