'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const test = require('node:test');

const data = JSON.parse(fs.readFileSync(process.env.BUILDER_ROLES_FIXTURE, 'utf8'));

test('linux builder role renders native platform and trust settings', () => {
  const { linux } = data;

  assert.equal(linux.hostPlatform, 'aarch64-linux');
  assert.equal(linux.hostName, 'builder-test');
  assert.equal(linux.nix.enabled, true);
  assert.deepEqual(linux.nix.experimentalFeatures, ['nix-command', 'flakes']);
  assert.deepEqual(linux.nix.extraPlatforms, []);
  assert.equal(linux.nix.maxJobs, 4);
  assert.equal(linux.nix.buildUsersGroup, 'nixbld');
  assert.deepEqual(linux.nix.trustedUsers, ['builder']);
  assert.equal(linux.wheelNeedsPassword, false);
  assert.equal(linux.builderUser.isNormalUser, true);
  assert.equal(linux.builderUser.group, 'builder');
});

test('linux builder role renders SSH, secret runtime paths, and tailnet identity', () => {
  const { linux } = data;

  assert.equal(linux.ssh.enable, true);
  assert.equal(linux.ssh.openFirewall, false);
  assert.deepEqual(linux.ssh.allowGroups, ['builder', 'wheel']);
  assert.equal(linux.ssh.passwordAuthentication, false);
  assert.equal(linux.ssh.permitRootLogin, 'no');
  assert.deepEqual(linux.ssh.hostKeys, [
    { path: '/run/secrets/test-host-key', type: 'ed25519' },
  ]);
  assert.deepEqual(linux.firewall.limaAllowedTCPPorts, [22]);
  assert.deepEqual(linux.firewall.tailscaleAllowedTCPPorts, [22]);
  assert.match(linux.authorizedKeysScript, /\/run\/secrets\/test-authorized-keys/);
  assert.match(linux.authorizedKeysScript, /\/home\/builder\/\.ssh/);
  assert.match(linux.authorizedKeysScript, /-o builder -g builder/);
  assert.match(linux.tailscaleAuthScript, /\/run\/secrets\/test-oauth/);
  assert.match(linux.tailscaleAuthScript, /--hostname=builder-test/);
  assert.match(linux.tailscaleAuthScript, /--advertise-tags=tag:test-builder/);
  assert.equal(linux.tailscale.enable, true);
  assert.equal(linux.tailscale.openFirewall, true);
  assert.deepEqual(linux.gc, {
    automatic: true,
    dates: ['daily'],
    options: '--delete-older-than 7d',
  });
  assert.deepEqual(linux.optimise, { automatic: true, dates: ['daily'] });
});

test('mac builder cache policy uses the supplied public trusts only', () => {
  const { macSubstituters } = data;

  assert.deepEqual(macSubstituters.substituters, ['https://cache.example.test/']);
  assert.deepEqual(macSubstituters.trustedPublicKeys, ['cache.example.test-1:AAAA']);
  assert.equal(macSubstituters.hasExtraPlatforms, false);
  assert.deepEqual(macSubstituters.failedAssertions, []);
});

test('mac builder cache policy rejects private caches, wrong systems, and extra platforms', () => {
  const {
    macSubstitutersPrivate,
    macSubstitutersWrongSystem,
    macSubstitutersExtraPlatforms,
  } = data;

  assert.ok(
    macSubstitutersPrivate.failedAssertions.includes(
      'mac-builder cache policy must not include a private cache host',
    ),
  );
  assert.ok(
    macSubstitutersWrongSystem.failedAssertions.includes(
      'mac-builder cache policy requires the configured builder system',
    ),
  );
  assert.ok(
    macSubstitutersExtraPlatforms.failedAssertions.includes(
      'mac-builder must not configure nix.settings.extra-platforms',
    ),
  );
});

test('portable builder operator tools resolve from the area', () => {
  const { operators } = data;

  assert.deepEqual(operators, {
    macBuilderDeploy: 'mac-builder-deploy',
    macBuilderReadiness: 'mac-builder-readiness',
    macBuilderSync: 'mac-builder-sync-from-1password',
    macBuilderTailscaleAuth: 'mac-builder-tailscale-auth',
    linuxBuilderSync: 'linux-builder-sync-from-1password',
    linuxBuilderLiveValidate: 'linux-builder-live-validate',
    darwinMachines: 'fabro-darwin-machines',
    darwinBuildSmoke: 'fabro-darwin-build-smoke',
  });
});
