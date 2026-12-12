'use strict';

const assert = require('node:assert/strict');
const childProcess = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

const { nixEvalJson, repoRoot } = require('./helpers');

const poison = {
  client: 'PRIVATE-CLIENT-KEY-FILE-CONTENTS-POISON-DO-NOT-LEAK',
  host: 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f linux-builder\n',
  authorized: 'AUTHORIZED-PUBLIC-KEY-FILE-CONTENTS-POISON-DO-NOT-LEAK',
};

function evaluateBuilder() {
  return nixEvalJson(`
    let
      flake = builtins.getFlake (toString ${JSON.stringify(repoRoot)});
      cfg = flake.darwinConfigurations.mac-builder.config;
      activation = cfg.system.activationScripts.postActivation.text;
      secret = cfg.sops.secrets."builder-authorized-keys";
    in {
      activation = activation;
      secretPath = secret.path;
      secretName = secret.name;
      opensshEnabled = cfg.services.openssh.enable;
      opensshExtraConfig = cfg.services.openssh.extraConfig;
      nixDarwinSshdConfig = cfg.environment.etc."ssh/sshd_config.d/100-nix-darwin.conf".text;
      tailscaleSsh = cfg.launchd.daemons.tailscaled.serviceConfig.ProgramArguments;
      authArgs = cfg.launchd.daemons.mac-builder-tailscale-auth.serviceConfig.ProgramArguments;
    }
  `);
}

function runActivationFixture(activation, state, authorizedKey = 'ssh-ed25519 AAAATEST authorized-client\n', options = {}) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'fabro-authorized-keys-'));
  try {
    const secretFile = path.join(directory, 'builder-authorized-keys');
    const sshDirectory = path.join(directory, 'nix-builder', '.ssh');
    if (state !== 'missing') {
      fs.writeFileSync(secretFile, state === 'empty' ? '' : authorizedKey);
    }
    const script = activation
      .replaceAll('/run/secrets/builder-authorized-keys', secretFile)
      .replaceAll('/Users/nix-builder/.ssh', sshDirectory);
    const shell = options.installStub
      ? script.replace(/install -d -m 0700[^\n]*/, 'mkdir -p "$ssh_dir"')
        .replace(/install -m 0600[^\n]*/, 'cp "$secret_file" "$authorized_keys"')
        .replace(/\/nix\/store\/[^\s"']*sops-install-secrets[^\s"']*\/bin\/sops-install-secrets/g, '/usr/bin/true')
      : script;
    const result = childProcess.spawnSync('/bin/sh', ['-c', shell], { encoding: 'utf8' });
    const installedAuthorizedKeys = fs.existsSync(path.join(sshDirectory, 'authorized_keys'))
      ? fs.readFileSync(path.join(sshDirectory, 'authorized_keys'), 'utf8')
      : null;
    return { ...result, installedAuthorizedKeys };
  } finally {
    fs.rmSync(directory, { recursive: true, force: true });
  }
}

function generateKeyPair(directory, name) {
  const privateKey = path.join(directory, name);
  childProcess.execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-C', name, '-f', privateKey]);
  return {
    privateKey: fs.readFileSync(privateKey, 'utf8'),
    publicKey: fs.readFileSync(`${privateKey}.pub`, 'utf8'),
    fingerprint: childProcess.execFileSync('ssh-keygen', ['-lf', `${privateKey}.pub`], { encoding: 'utf8' }).trim().split(/\s+/)[1],
  };
}

function fingerprint(publicKey, directory) {
  const keyFile = path.join(directory, 'candidate.pub');
  fs.writeFileSync(keyFile, publicKey);
  return childProcess.execFileSync('ssh-keygen', ['-lf', keyFile], { encoding: 'utf8' }).trim().split(/\s+/)[1];
}

test('builder activation aborts when authorized build keys are missing or empty', () => {
  const config = evaluateBuilder();
  assert.equal(config.secretPath, '/run/secrets/builder-authorized-keys');
  assert.equal(config.secretName, 'builder-authorized-keys');
  assert.match(config.activation, /if \[ ! -s "\$secret_file" \]/);
  assert.match(config.activation, /required sops secret builder-authorized-keys is missing or empty/);

  for (const state of ['missing', 'empty']) {
    const result = runActivationFixture(config.activation, state);
    assert.notEqual(result.status, 0, `${state} secret unexpectedly passed activation`);
    assert.match(result.stderr, /builder-authorized-keys is missing or empty/);
  }
});

test('activation installs configured authorized keys for stock OpenSSH identity lookup', (t) => {
  const config = evaluateBuilder();
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'fabro-authorized-identity-'));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  const authorized = generateKeyPair(directory, 'authorized');
  const outsider = generateKeyPair(directory, 'outsider');
  const authorizedPayload = authorized.publicKey.replace(/\s+[^\s]+\s*$/, ` ${poison.authorized}\n`);
  const result = runActivationFixture(config.activation, 'present', authorizedPayload, { installStub: true });
  assert.equal(result.status, 0, result.stderr);
  const installed = result.installedAuthorizedKeys;
  assert.equal(typeof installed, 'string', 'activation did not install authorized_keys');
  assert.equal(fingerprint(installed, directory), authorized.fingerprint);
  assert.ok(!installed.includes(outsider.publicKey.trim()));
  assert.notEqual(fingerprint(outsider.publicKey, directory), authorized.fingerprint);
  assert.match(config.activation, /authorized_keys="\$ssh_dir\/authorized_keys"/);
  assert.equal(config.opensshEnabled, true);
  assert.match(config.activation, /ssh_dir="\/Users\/nix-builder\/\.ssh"/);
  assert.match(config.activation, /authorized_keys="\$ssh_dir\/authorized_keys"/);
  assert.match(config.opensshExtraConfig, /PasswordAuthentication no/);
  assert.doesNotMatch(config.opensshExtraConfig, /AuthorizedKeys(?:Command|File)/i);
  assert.doesNotMatch(config.nixDarwinSshdConfig, /AuthorizedKeys(?:Command|File)/i);
  assert.doesNotMatch(config.activation, /AuthorizedKeysCommand|tailscale|tailnet/i);
  assert.doesNotMatch(config.opensshExtraConfig, /tailscale|tailnet/i);
  assert.doesNotMatch(config.nixDarwinSshdConfig, /tailscale|tailnet/i);
  assert.ok(installed.includes(poison.authorized), 'synthetic authorized-key payload was not installed');
  assert.doesNotMatch(JSON.stringify(config.tailscaleSsh), /AuthorizedKeysCommand|authorized_keys/i);
});

