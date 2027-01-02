# Operator inventory. Include the retired VM configurations while their
# checked-in stores are maintained, without publishing them as deployable hosts.
{ lib, self }:
let
  personal = self.darwinConfigurations.Brandons-MacBook-Pro.config;
  mcp = personal.home-manager.users.${personal.system.primaryUser}.home.mcp;
  builderClientKey = "op://Infrastructure/mpbezzwylhzlupl7epao2mp5za/private key?ssh-format=openssh";
  builderSources = {
    builder-authorized-keys = "op://Infrastructure/mac-builder authorized keys/notesPlain";
    builder-tailscale-oauth-secret = "op://Infrastructure/mac-builder Tailscale OAuth/Client Secret";
  };
  grafanaItem = "op://Infrastructure/grafana cloud metrics write token";
  grafanaSources = {
    grafana-cloud-otel-username = "${grafanaItem}/username";
    grafana-cloud-otel-password = "${grafanaItem}/password";
  };
  ingressSources = {
    sysupdate-rsync-release-pinned-cert = "op://Infrastructure/Hephaestus Secure Boot PKI/db.pem";
    sysupdate-rsync-credential = "op://Infrastructure/sysupdate rsync password/password";
  };
  builderHost = name: item: {
    file = "${name}.yaml";
    ageKey = "sops-age-key-${name}";
    sshHostKeyPin = "certificates/${name}/ssh_host_ed25519_key.pub";
    sources = builderSources // {
      builder-ssh-host-key = "op://Infrastructure/${item}/private key?ssh-format=openssh";
    };
  };
  carryFrom =
    config: sources:
    lib.subtractLists (builtins.attrNames sources) (
      lib.unique (map (secret: secret.key) (builtins.attrValues config.sops.secrets))
    );
  personalSources =
    mcp.keychainSecrets
    // lib.optionalAttrs (mcp.ghAuthToken != null) {
      gh-token = mcp.ghAuthToken;
    }
    // {
      linux-builder-client-key = builderClientKey;
      mac-builder-ssh-private-key = builderClientKey;
    };
in
{
  Brandons-MacBook-Pro = {
    file = "Brandons-MacBook-Pro.yaml";
    ageKey = "sops-age-key-personal";
    sources = personalSources;
    carry = carryFrom personal personalSources;
  };
  fabro-vm = {
    file = "fabro-vm.yaml";
    ageKey = "sops-age-key-fabro";
    sources = import ../configurations/fabro-vm/one-password-secrets.nix;
    # The archived profile is not a root NixOS configuration; preserve any
    # unmanaged entries rather than guessing which are safe to drop.
    preserveExisting = true;
  };
  hephaestus =
    let
      host = builderHost "hephaestus" "Hephaestus Host Key";
      sources = host.sources // grafanaSources // ingressSources;
    in
    host
    // {
      inherit sources;
      carry = carryFrom self.nixosConfigurations.hephaestus.config sources;
    };
  Talos = {
    file = "Talos.yaml";
    ageKey = "sops-age-key-talos";
    sources = {
      litellm-master-key = "op://Private/LiteLLM/Master Key";
      opencode-api-key = "op://Private/OpenCode/API Key";
      github-token = "op://Private/GitHub/Tokens/Fabro";
      tailscale-oauth-secret = "op://Infrastructure/iii tailscale oauth credentials/client secret";
    }
    // grafanaSources
    // ingressSources;
  };
  linux-builder = builderHost "linux-builder" "Linux-Builder Host Key" // {
    # No static recipient is recorded for this retired guest.
    deriveRecipient = true;
  };
  mac-builder = {
    file = "mac-builder.yaml";
    ageKey = "sops-age-key-mac-builder";
    sources = builderSources // {
      builder-tailscale-oauth-client-id = "op://Infrastructure/mac-builder Tailscale OAuth/Client ID";
    };
  };
}
