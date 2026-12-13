'use strict';

// Combined negative-fixture suite for task 6.4. Every checked-in fixture under
// `fixtures/` perturbs exactly one required setting, so this suite proves the
// named invariant fails for that setting while the existing Darwin path is
// still asserted independently. The fixtures are evaluated through the real
// flake configurations, not synthesized objects.
const assert = require('node:assert/strict');
const path = require('node:path');
const test = require('node:test');

const { nixEvalJson, repoRoot } = require('./helpers');

const fixtureDirectory = path.join(repoRoot, 'tests/linux-nix-remote-builder/fixtures');
const nixString = (value) => JSON.stringify(value);
const fixtureModule = (name, args = '') =>
  `(import ${nixString(path.join(fixtureDirectory, `${name}.nix`))} { ${args} })`;

const darwinEndpoint = 'ssh-ng://nix-builder@mac-builder.tuxedo-musical.ts.net';
const linuxEndpoint = 'ssh-ng://builder@linux-builder.tuxedo-musical.ts.net';
const linuxSystem = 'aarch64-linux';
const linuxClientKeyPath = '/run/secrets/linux-builder-client-key';
const darwinClientKeyPath = '/run/secrets/mac-builder-ssh-private-key';
const darwinHostKeyBase64 =
  'c3NoLWVkMjU1MTkgQUFBQUMzTnphQzFsWkRJMU5URTVBQUFBSU1XOEpoU2lLaXA3aVlHc3AyY08zVTBJTmNYeTliZkNRU0lPVEdvejRPcUkK';

function evaluateBuilderHost(extraModules = []) {
  return nixEvalJson(`
    let
      flake = builtins.getFlake (toString ${nixString(repoRoot)});
      cfg = (flake.nixosConfigurations.linux-builder.extendModules {
        modules = [ ${extraModules.join('\n')} ];
      }).config;
    in
    {
      hostPlatform = cfg.nixpkgs.hostPlatform.system;
      extraPlatforms = cfg.nix.settings.extra-platforms;
    }
  `);
}

function evaluatePersonalHost(extraModules = []) {
  return nixEvalJson(`
    let
      flake = builtins.getFlake (toString ${nixString(repoRoot)});
      lib = flake.inputs.nixpkgs.lib;
      cfg = (flake.darwinConfigurations."Brandons-MacBook-Pro".extendModules {
        modules = [ ${extraModules.join('\n')} ];
      }).config;
      buildersValue = cfg.nix.settings.builders;
      buildersText =
        if lib.hasPrefix "@" buildersValue
        then builtins.readFile (lib.removePrefix "@" buildersValue)
        else buildersValue;
    in
    {
      builder = {
        cpus = cfg.home-manager.users.brandonmcnama.virtualisation.limaLinuxBuilder.cpus;
        memory = cfg.home-manager.users.brandonmcnama.virtualisation.limaLinuxBuilder.memory;
        disk = cfg.home-manager.users.brandonmcnama.virtualisation.limaLinuxBuilder.disk;
      };
      maxJobs = cfg.nix.settings.max-jobs;
      distributedBuilds = cfg.nix.distributedBuilds;
      buildersText = buildersText;
    }
  `);
}

// Shared invariants. Each one names the requirement it protects so a fixture
// can prove that its perturbed setting is the one that fails the check.
function assertBuilderCapability(config) {
  assert.equal(
    config.hostPlatform,
    'aarch64-linux',
    'the Linux builder must be a native aarch64-linux NixOS host (Requirements 1.1, 1.3, 5.1)',
  );
  assert.deepEqual(
    config.extraPlatforms,
    [],
    'the Linux builder must not advertise extra execution platforms (Requirement 1.2)',
  );
}

function assertVmResources(builder) {
  assert.equal(builder.cpus, 4, 'the Linux builder VM must allocate 4 CPUs (Requirements 2.1, 5.2)');
  assert.equal(builder.memory, '8GiB', 'the Linux builder VM must allocate 8 GiB (Requirements 2.2, 5.2)');
  assert.equal(builder.disk, '128GiB', 'the Linux builder VM must allocate 128 GiB (Requirements 2.3, 5.2)');
}

function personalRecords(config) {
  const records = config.buildersText.trimEnd().split('\n');
  assert.equal(
    records.length,
    2,
    'the personal builders file must contain the Darwin and Linux machine records (Requirement 3.3)',
  );
  return records.map((line) => line.split(' '));
}

function assertPersonalDarwinDispatchUnchanged(config) {
  const [darwin] = personalRecords(config);
  assert.equal(darwin[0], darwinEndpoint, 'the existing Darwin machine entry must keep its endpoint (Requirement 3.3)');
  assert.equal(darwin[1], 'aarch64-darwin', 'the existing Darwin machine entry must keep its system (Requirement 3.3)');
  assert.equal(darwin[2], darwinClientKeyPath, 'the existing Darwin machine entry must keep its runtime key (Requirement 3.3)');
  assert.equal(darwin[3], '8', 'the existing Darwin machine entry must keep its eight jobs (Requirement 3.3)');
  assert.equal(darwin[4], '1', 'the existing Darwin machine entry must keep its speed factor (Requirement 3.3)');
  assert.equal(darwin[7], darwinHostKeyBase64, 'the existing Darwin host-key pin must not change (Requirement 3.3)');
}

function assertPersonalLinuxDispatch(config) {
  const [, linux] = personalRecords(config);
  assert.equal(linux[0], linuxEndpoint, 'the personal Mac must dispatch aarch64-linux to the Linux builder (Requirement 3.2)');
  assert.equal(linux[1], linuxSystem, 'the personal Linux entry must support only aarch64-linux (Requirements 1.2, 3.2)');
  assert.equal(
    linux[2],
    linuxClientKeyPath,
    'the personal Linux entry must reference the dedicated runtime SOPS key path (Requirement 3.2)',
  );
  assert.equal(linux[3], '4', 'the personal Linux entry must allow four remote jobs (Requirement 3.2)');
  assert.equal(linux[4], '1', 'the personal Linux entry must use speed factor 1 (Requirement 3.2)');
}

function assertPersonalNoLocalBuildPolicy(config) {
  assert.equal(config.maxJobs, 0, 'the personal host must keep max-jobs = 0 (Requirements 3.2, 3.3)');
  assert.equal(
    config.distributedBuilds,
    false,
    'the personal host must not enable global distributed builds (Requirement 3.3)',
  );
}

test('the unmodified builder, VM, and client wiring passes every combined invariant', () => {
  const builder = evaluateBuilderHost();
  assertBuilderCapability(builder);

  const personal = evaluatePersonalHost();
  assertVmResources(personal.builder);
  assertPersonalDarwinDispatchUnchanged(personal);
  assertPersonalLinuxDispatch(personal);
  assertPersonalNoLocalBuildPolicy(personal);
});

test('a wrong builder platform fails the builder-capability check', () => {
  const builder = evaluateBuilderHost([
    fixtureModule('builder-capability', 'hostPlatform = "x86_64-linux";'),
  ]);

  assert.equal(builder.hostPlatform, 'x86_64-linux', 'the fixture must really change the platform');
  assert.throws(() => assertBuilderCapability(builder), /native aarch64-linux/);
});

test('an extra builder execution platform fails the builder-capability check', () => {
  const builder = evaluateBuilderHost([
    fixtureModule('builder-capability', 'extraPlatforms = [ "x86_64-linux" ];'),
  ]);

  assert.deepEqual(builder.extraPlatforms, ['x86_64-linux'], 'the fixture must really add a platform');
  assert.throws(() => assertBuilderCapability(builder), /extra execution platforms/);
});

for (const [name, argument, expected] of [
  ['CPU', 'cpus = 2;', /4 CPUs/],
  ['memory', 'memory = "4GiB";', /8 GiB/],
  ['disk', 'disk = "64GiB";', /128 GiB/],
]) {
  test(`a changed Linux builder ${name} allocation fails the VM-resource check`, () => {
    const personal = evaluatePersonalHost([fixtureModule('vm-resources', argument)]);

    assert.throws(() => assertVmResources(personal.builder), expected);
    // The Darwin record must stay correct even when the VM resource drifts.
    assertPersonalDarwinDispatchUnchanged(personal);
    assertPersonalLinuxDispatch(personal);
  });
}

test('a personal Linux route on an unsupported system fails the dispatch check', () => {
  const personal = evaluatePersonalHost([
    fixtureModule('personal-client-dispatch', 'system = "aarch64-darwin";'),
  ]);

  assert.match(
    personal.buildersText,
    /ssh-ng:\/\/builder@linux-builder\.tuxedo-musical\.ts\.net aarch64-darwin /,
    'the fixture must really change the personal Linux system',
  );
  assert.throws(() => assertPersonalLinuxDispatch(personal), /only aarch64-linux/);
  // The Darwin record and VM resources stay independently asserted.
  assertPersonalDarwinDispatchUnchanged(personal);
  assertVmResources(personal.builder);
});
