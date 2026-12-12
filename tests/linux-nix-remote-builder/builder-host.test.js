'use strict';

const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

const { nixEvalJson, repoRoot } = require('./helpers');

function evalBuilder(extraModule = null) {
  const host = extraModule
    ? `flake.nixosConfigurations.linux-builder.extendModules { modules = [ (${extraModule}) ]; }`
    : `flake.nixosConfigurations.linux-builder`;
  const expression = `
    let
      flake = builtins.getFlake (toString ${JSON.stringify(repoRoot)});
      host = ${host};
      cfg = host.config;
    in
    {
      hostPlatform = cfg.nixpkgs.hostPlatform.system;
      nixEnabled = cfg.nix.enable;
      experimentalFeatures = cfg.nix.settings.experimental-features;
      extraPlatforms = cfg.nix.settings.extra-platforms;
      maxJobs = cfg.nix.settings.max-jobs;
      buildUsersGroup = cfg.nix.settings.build-users-group;
      trustedUsers = cfg.nix.settings.trusted-users;
      wheelNeedsPassword = cfg.security.sudo.wheelNeedsPassword;
      lima = {
        enabled = cfg.services.lima.enable;
        initServiceExists = cfg.systemd.services ? lima-init;
        guestAgentWantedBy = cfg.systemd.services.lima-guestagent.wantedBy;
      };
      builderUser = {
        isNormalUser = cfg.users.users.builder.isNormalUser;
        isSystemUser = cfg.users.users.builder.isSystemUser;
        group = cfg.users.users.builder.group;
        createHome = cfg.users.users.builder.createHome;
        extraGroups = cfg.users.users.builder.extraGroups;
      };
      builderSecret = {
        path = cfg.sops.secrets."builder-authorized-keys".path;
        sopsFile = toString cfg.sops.secrets."builder-authorized-keys".sopsFile;
        sopsFileContext = builtins.getContext "\${cfg.sops.secrets."builder-authorized-keys".sopsFile}";
        owner = cfg.sops.secrets."builder-authorized-keys".owner;
        mode = cfg.sops.secrets."builder-authorized-keys".mode;
      };
      tailscaleSecret = {
        path = cfg.sops.secrets."builder-tailscale-oauth-secret".path;
        owner = cfg.sops.secrets."builder-tailscale-oauth-secret".owner;
        mode = cfg.sops.secrets."builder-tailscale-oauth-secret".mode;
      };
      hostKeySecret = {
        path = cfg.sops.secrets."builder-ssh-host-key".path;
        sopsFile = toString cfg.sops.secrets."builder-ssh-host-key".sopsFile;
        owner = cfg.sops.secrets."builder-ssh-host-key".owner;
        mode = cfg.sops.secrets."builder-ssh-host-key".mode;
      };
      sopsActivation = {
        enabled = cfg.sops.useSystemdActivation;
        installerServiceExists = cfg.systemd.services ? sops-install-secrets;
        installerPreStart = (cfg.systemd.services.sops-install-secrets or { }).preStart or "";
        installerWantedBy = (cfg.systemd.services.sops-install-secrets or { }).wantedBy or [ ];
        ageKeyFile = cfg.sops.age.keyFile;
      };
      tailscale = {
        enable = cfg.services.tailscale.enable;
        openFirewall = cfg.services.tailscale.openFirewall;
        authKeyFile = cfg.services.tailscale.authKeyFile;
      };
      tailscaleAuthService = {
        after = cfg.systemd.services.builder-tailscale-auth.after;
        requires = cfg.systemd.services.builder-tailscale-auth.requires;
        script = cfg.systemd.services.builder-tailscale-auth.script;
        serviceConfig = cfg.systemd.services.builder-tailscale-auth.serviceConfig;
        tailscaleCli = "\${cfg.services.tailscale.package}/bin/tailscale";
      };
      ssh = {
        enable = cfg.services.openssh.enable;
        openFirewall = cfg.services.openssh.openFirewall;
        hostKeys = cfg.services.openssh.hostKeys;
        settings = cfg.services.openssh.settings;
        allowGroups = cfg.services.openssh.settings.AllowGroups or [ ];
        allowUsers = cfg.services.openssh.settings.AllowUsers or [ ];
      };
      sshFirewall = {
        globalAllowedTCPPorts = cfg.networking.firewall.allowedTCPPorts;
        limaAllowedTCPPorts = cfg.networking.firewall.interfaces.eth0.allowedTCPPorts;
        limaPredictableAllowedTCPPorts = cfg.networking.firewall.interfaces.enp0s1.allowedTCPPorts;
        tailscaleInterface = cfg.services.tailscale.interfaceName;
        tailscaleAllowedTCPPorts = cfg.networking.firewall.interfaces."\${cfg.services.tailscale.interfaceName}".allowedTCPPorts;
      };
      materializer = {
        after = cfg.systemd.services.builder-authorized-keys.after;
        before = cfg.systemd.services.builder-authorized-keys.before;
        requires = cfg.systemd.services.builder-authorized-keys.requires;
        script = cfg.systemd.services.builder-authorized-keys.script;
        serviceConfig = cfg.systemd.services.builder-authorized-keys.serviceConfig;
      };
      sshd = {
        after = cfg.systemd.services.sshd.after;
        requires = cfg.systemd.services.sshd.requires;
      };
      sshdKeygen = {
        after = cfg.systemd.services.sshd-keygen.after;
        requires = cfg.systemd.services.sshd-keygen.requires;
      };
      garbageCollection = {
        automatic = cfg.nix.gc.automatic;
        dates = cfg.nix.gc.dates;
        options = cfg.nix.gc.options;
      };
      optimisation = {
        automatic = cfg.nix.optimise.automatic;
        dates = cfg.nix.optimise.dates;
      };
      hostName = cfg.networking.hostName;
      bootFilesystem = {
        device = cfg.fileSystems."/boot".device;
        fsType = cfg.fileSystems."/boot".fsType;
      };
      grubConfigurationLimit = cfg.boot.loader.grub.configurationLimit;
      # The portable host must not depend on the personal host's Lima modules.
      hasLimaVM = cfg.virtualisation ? limaVM;
      hasLimaMacGuest = cfg.virtualisation ? limaMacGuest;
    }
  `;

  return nixEvalJson(expression);
}

// Shared invariant checks so a test-only overlay can prove that a perturbed
// host render is rejected instead of silently passing the suite.
test('SOPS activation fails clearly when the encrypted store or age key is missing', () => {
  const cfg = evalBuilder();
  const preStart = cfg.sopsActivation.installerPreStart;

  assert.match(preStart, /required encrypted SOPS store is missing or empty/);
  assert.match(preStart, /required SOPS age key is missing/);
  assert.match(preStart, /secrets\/linux-builder\.yaml/);
  assert.match(preStart, /\/var\/lib\/sops-nix\/key\.txt/);

  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'linux-builder-sops-'));
  try {
    const scriptPath = path.join(tempRoot, 'sops-pre-start');
    fs.writeFileSync(scriptPath, preStart, { mode: 0o700 });

    const provisionedRoot = path.join(tempRoot, 'repo');
    const storePath = path.join(provisionedRoot, 'secrets/linux-builder.yaml');
    const keyPath = path.join(tempRoot, 'age-key.txt');
    fs.mkdirSync(path.dirname(storePath), { recursive: true });
    fs.writeFileSync(storePath, '');
    fs.writeFileSync(keyPath, 'fixture age key');
    const configuredStorePath = preStart.match(/required encrypted SOPS store is missing or empty at (.*); provision it/)[1];
    const provisionedScript = preStart
      .replaceAll(configuredStorePath, storePath)
      .replaceAll('/var/lib/sops-nix/key.txt', keyPath);
    fs.writeFileSync(scriptPath, provisionedScript, { mode: 0o700 });
    const emptyStore = childProcess.spawnSync('/bin/bash', [scriptPath], { encoding: 'utf8' });
    assert.notEqual(emptyStore.status, 0);
    assert.match(emptyStore.stderr, /required encrypted SOPS store is missing or empty/);

    fs.writeFileSync(storePath, 'fixture encrypted store');
    fs.writeFileSync(keyPath, 'fixture age key');

    const provisioned = childProcess.spawnSync('/bin/bash', [scriptPath], { encoding: 'utf8' });
    assert.equal(provisioned.status, 0, provisioned.stderr);

    fs.rmSync(keyPath);
    const missingKey = childProcess.spawnSync('/bin/bash', [scriptPath], { encoding: 'utf8' });
    assert.notEqual(missingKey.status, 0);
    assert.match(missingKey.stderr, /required SOPS age key is missing/);
  } finally {
    fs.rmSync(tempRoot, { recursive: true, force: true });
  }
});

