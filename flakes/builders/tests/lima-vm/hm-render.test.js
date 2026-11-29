'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const { builder, builderGuestFailure, failures, lima, platformGate } = require('./helpers');

const darwinTest = lima.enabled === null ? test.skip : test;
const linuxTest = lima.enabled === null ? test : test.skip;

test('builder adapter renders an independent NixOS Lima instance', () => {
  const rendered = builder;

  assert.equal(rendered.enable, true);
  assert.equal(rendered.name, 'linux-builder');
  assert.equal(rendered.hostname, 'linux-builder');
  assert.equal(rendered.guestSystem, 'linux-builder');
  assert.match(rendered.packageName, /^lima-\d/);
  assert.match(rendered.configYaml, /location: ?['"]?https:\/\/github\.com\/nixos-lima\/nixos-lima\/releases\/download\/v0\.2\.2\/nixos-lima-v0\.2\.2-aarch64\.qcow2/);
  assert.match(rendered.configYaml, /digest: ?['"]?sha512:bfcb703cdbad28cfd27438dc009408a859f3c4f575d3598d9627ea712c66128e0fa015de2010ce42bb724abc49f45029a4fc81891fb1a04c567378a6fdf31903/);
  assert.match(rendered.configYaml, /vmType: ?['"]?vz/);
  assert.match(rendered.configYaml, /arch: ?['"]?aarch64/);
  assert.match(rendered.configYaml, /cpus: ?['"]?4/);
  assert.match(rendered.configYaml, /memory: ?['"]?8GiB/);
  assert.match(rendered.configYaml, /disk: ?['"]?128GiB/);

  // Dynamic port forwarding is disabled by Lima's catch-all ignore rule.
  assert.match(rendered.configYaml, /\s*guestIP: ?['"]?0\.0\.0\.0['"]?/);
  assert.match(rendered.configYaml, /\s*guestIPMustBeZero: ?false/);
  assert.match(rendered.configYaml, /\s*proto: ?['"]?any['"]?/);
  assert.match(rendered.configYaml, /\s*ignore: ?true/);
  assert.doesNotMatch(rendered.configYaml, /\s*guestPort: ?68\b/);
});

test('builder adapter exposes its dedicated lifecycle and deployment wiring', () => {
  const rendered = builder;

  assert.equal(rendered.hasAgent, true);
  assert.equal(rendered.agent.enable, true);
  assert.equal(rendered.agent.config.Label, 'dev.dwsr.lima-linux-builder');
  assert.match(rendered.agent.config.ProgramArguments[0], /lima-linux-builder-supervisor$/);
  assert.equal(rendered.agent.config.RunAtLoad, true);
  assert.equal(rendered.agent.config.KeepAlive.SuccessfulExit, false);
  assert.equal(rendered.agent.config.ProcessType, 'Background');
  assert.ok(rendered.supervisorText.includes('limactl --tty=false create --name="$name" "$config"'));
  assert.ok(rendered.supervisorText.includes('exec limactl --tty=false start --foreground "$name"'));
  assert.ok(
    rendered.packages.includes('linux-builder-deploy'),
    `expected linux-builder-deploy in home.packages, got: ${JSON.stringify(rendered.packages)}`,
  );

  const deploy = rendered.deployText;
  assert.ok(deploy, 'expected virtualisation.limaLinuxBuilder._deploy to render');
  assert.ok(deploy.includes('usage: linux-builder-deploy [REPO]'));
  assert.ok(deploy.includes('[ ! -f "$repo/flake.nix" ] || [ ! -f "$repo/flake.lock" ]'));
  assert.ok(deploy.includes('ssh -F "$sshConfig" "$remoteHost" "$@"'));
  assert.ok(deploy.includes('sshConfig="$LIMA_HOME/$name/ssh.config"'));
  assert.ok(!deploy.includes('remote -- '));
  assert.ok(deploy.includes('tar --exclude=.git'));
  assert.ok(deploy.includes('-cf - -C "$repo" .'));
  assert.ok(deploy.includes("system=linux-builder\n"));
  assert.ok(deploy.includes("nixos-rebuild switch --sudo --no-update-lock-file --flake '$scratch#$system'"));
});

test('builder guest identity cannot drift from its dedicated instance', () => {
  assert.equal(
    builderGuestFailure,
    true,
    'a limaLinuxBuilder instance with a foreign guestSystem must fail evaluation',
  );
});

test('disabled configuration registers no launchd agent', () => {
  const rendered = lima.disabled;

  assert.equal(rendered.hasAgent, false);
  assert.equal(rendered.agent, null);
  assert.equal(rendered.configYaml, null);
  assert.equal(rendered.supervisorText, null);
});

darwinTest('enabled configuration registers the launchd agent on lima defaults', () => {
  const rendered = lima.enabled.defaults;

  assert.equal(rendered.hasAgent, true);
  assert.equal(rendered.packageName, 'lima-2.3.0');
  assert.equal(rendered.agent.enable, true);

  const { config } = rendered.agent;
  assert.equal(config.Label, 'dev.dwsr.lima-fabro');
  assert.match(config.ProgramArguments[0], /lima-fabro-supervisor$/);
  assert.equal(config.RunAtLoad, true);
  assert.equal(config.KeepAlive.SuccessfulExit, false);
  assert.equal(config.ProcessType, 'Background');

  assert.equal(
    config.EnvironmentVariables.LIMA_HOME,
    '/Users/fabro-test/.local/state/lima',
  );
  assert.equal(config.EnvironmentVariables.HOME, '/Users/fabro-test');

  const pathComponents = config.EnvironmentVariables.PATH.split(':');
  assert.ok(
    pathComponents.some((entry) => /lima-\d.*\/bin$/.test(entry)),
    `expected the lima package in PATH, got: ${config.EnvironmentVariables.PATH}`,
  );
  assert.ok(
    pathComponents.some((entry) => /openssh.*\/bin$/.test(entry)),
    `expected nix openssh in PATH for the hostagent's ssh/ssh-keygen, got: ${config.EnvironmentVariables.PATH}`,
  );
  assert.deepStrictEqual(pathComponents.slice(-5), [
    '/usr/local/bin',
    '/usr/bin',
    '/bin',
    '/usr/sbin',
    '/sbin',
  ]);

  assert.equal(config.StandardOutPath, '/Users/fabro-test/Library/Logs/lima-vm/lima-fabro.log');
  assert.equal(
    config.StandardErrorPath,
    '/Users/fabro-test/Library/Logs/lima-vm/lima-fabro.error.log',
  );

  assert.ok(
    rendered.packages.some((name) => name.startsWith('lima-')),
    `expected the lima package in home.packages, got: ${JSON.stringify(rendered.packages)}`,
  );
  assert.ok(
    rendered.packages.some((name) => name.startsWith('lima-vmctl')),
    `expected lima-vmctl in home.packages, got: ${JSON.stringify(rendered.packages)}`,
  );
});

darwinTest('rendered Lima YAML matches the module defaults', () => {
  const rendered = lima.enabled.defaults;

  const yaml = rendered.configYaml;
  assert.ok(yaml, 'expected virtualisation.limaVM._configYaml to render');

  assert.match(yaml, /images:/);
  assert.match(
    yaml,
    /location: ?['"]?https:\/\/github\.com\/nixos-lima\/nixos-lima\/releases\/download\/v0\.2\.2\/nixos-lima-v0\.2\.2-(aarch64|x86_64)\.qcow2/,
  );
  assert.match(yaml, /arch: ?['"]?(aarch64|x86_64)['"]?/);
  assert.match(yaml, /digest: ?['"]?sha512:[0-9a-f]+['"]?/);

  assert.match(yaml, /vmType: ?['"]?vz['"]?/);
  assert.match(yaml, /cpus: ?8\b/);
  assert.match(yaml, /memory: ?['"]?12GiB['"]?/);
  assert.match(yaml, /disk: ?['"]?128GiB['"]?/);

  assert.match(yaml, /mounts: ?\[\]/);
  assert.match(yaml, /containerd:\n(?:.*\n)*?\s+system: ?false/);
  assert.match(yaml, /containerd:\n(?:.*\n)*?\s+user: ?false/);

  // Dynamic port forwarding is disabled by Lima's catch-all ignore rule:
  // no guest listener is mirrored onto the host loopback.
  assert.match(yaml, /\s*guestIP: ?['"]?0\.0\.0\.0['"]?/);
  assert.match(yaml, /\s*guestIPMustBeZero: ?false/);
  assert.match(yaml, /\s*proto: ?['"]?any['"]?/);
  assert.match(yaml, /\s*ignore: ?true/);
  assert.doesNotMatch(yaml, /\s*guestPort: ?68\b/);
});

darwinTest('explicit portForwards render before the catch-all ignore rule', () => {
  const rendered = lima.enabled.portForwards;

  const yaml = rendered.configYaml;
  const explicit = yaml.indexOf('guestPort: 4000');
  const catchAll = yaml.indexOf('guestIPMustBeZero: false');

  assert.ok(explicit >= 0, `expected the explicit forward in the YAML, got: ${yaml}`);
  assert.ok(
    catchAll > explicit,
    `expected the catch-all to follow the explicit forward, got: ${yaml}`,
  );
});

darwinTest('mounts entries render into the Lima YAML', () => {
  const rendered = lima.enabled.mounts;

  const yaml = rendered.configYaml;
  assert.match(yaml, /mounts:\n/);
  assert.match(yaml, /location: ?['"]?~\/\.local\/state\/fabro['"]?/);
  assert.match(yaml, /mountPoint: ?['"]?\/var\/lib\/fabro['"]?/);
  assert.match(yaml, /writable: ?true/);

  // The activation pre-creates the host share source ("~/.local/state/
  // fabro" expanded to the configuring user's home) alongside the other
  // lima dirs.
  const dirsData = rendered.limaDirsActivationData;
  assert.ok(dirsData, 'expected home.activation.limaVmDirs to render');
  assert.match(dirsData, /\/Users\/fabro-test\/\.local\/state\/fabro/);
});

darwinTest('supervisor creates the instance on first run and supervises in the foreground', () => {
  const rendered = lima.enabled.defaults;

  const wrapper = rendered.supervisorText;
  assert.ok(wrapper, 'expected virtualisation.limaVM._supervisor to render');

  assert.match(
    wrapper,
    /export LIMA_HOME=?['"]?\/Users\/fabro-test\/\.local\/state\/lima['"]?/,
  );

  // Missing instance: create from the module-rendered config (the bare
  // `limactl start NAME` fallback would create the default Ubuntu template
  // instead of the module's NixOS Lima config).
  assert.match(
    wrapper,
    /if ! limactl list --json "\$name" >\/dev\/null 2>&1; then/,
  );
  assert.match(
    wrapper,
    /limactl --tty=false create --name="\$name" "\$config"/,
  );

  // Supervise in the foreground, mirroring Lima's own autostart
  // LaunchAgent; an already-running instance returns success (exit 0), so
  // launchd's KeepAlive.SuccessfulExit=false leaves it alone.
  assert.match(
    wrapper,
    /exec limactl --tty=false start --foreground "\$name"/,
  );
});

darwinTest('custom instance name propagates to the agent and plist label', () => {
  const rendered = lima.enabled.customName;

  assert.deepEqual(rendered.agentNames, [ 'lima-other-vm' ]);
  assert.equal(rendered.agent.config.Label, 'dev.dwsr.lima-other-vm');
  assert.match(rendered.agent.config.ProgramArguments[0], /lima-other-vm-supervisor$/);
  assert.equal(
    rendered.agent.config.StandardOutPath,
    '/Users/fabro-test/Library/Logs/lima-vm/lima-other-vm.log',
  );
});

linuxTest('enabling virtualisation.limaVM on a non-Darwin host fails the platform gate', () => {
  assert.equal(platformGate, true);
});

darwinTest('invalid instance names fail the eval loudly', () => {
  assert.equal(
    failures.invalidName,
    true,
    'virtualisation.limaVM.name must reject a name lima cannot manage',
  );
});

darwinTest('default configuration renders only the podman-group provision', () => {
  const rendered = lima.enabled.defaults;

  const yaml = rendered.configYaml;
  assert.match(yaml, /provision:\n/);
  assert.match(yaml, /mode: ?['"]?system['"]?/);
  // lima-init creates the cidata user imperatively, so it cannot be declared
  // in users.users; it owns /run/host-services, which the provision uses to
  // identify it without referencing Lima's internal environment variables.
  // (Lima's YAML round-trip of the folded double-quoted scalar is
  // byte-exact — verified against a throwaway `limactl create --name rtt`
  // instance reading the provision script back.)
  assert.match(yaml, /grep -q '\^podman:' \/etc\/group/);
  assert.match(yaml, /usermod -aG podman/);
  assert.match(yaml, /stat -c %U \/run\/host-services/);
  assert.doesNotMatch(yaml, /LIMA_CIDATA/);
  assert.doesNotMatch(yaml, /\/proc\/sys\/kernel\/hostname/); // hostname unset
});

darwinTest('setting hostname adds a booted-every-boot provisioning script', () => {
  const rendered = lima.enabled.hostname;

  assert.match(rendered.configYaml, /provision:\n/);
  assert.match(rendered.configYaml, /mode: ?['"]?system['"]?/);
  assert.match(
    rendered.configYaml,
    /echo ?['"]?fabro['"]? ?>>?\/proc\/sys\/kernel\/hostname/,
  );
});

darwinTest('guestSystem unset ships no deploy script', () => {
  const rendered = lima.enabled.defaults;

  assert.equal(rendered.deployText, null);
  assert.ok(
    !rendered.packages.some((name) => name.startsWith('lima-vm-deploy')),
    `unexpected lima-vm-deploy in home.packages: ${JSON.stringify(rendered.packages)}`,
  );
});

darwinTest('guestSystem ships a deploy script with tar-over-ssh and no repo clone', () => {
  const rendered = lima.enabled.guestSystem;

  const deploy = rendered.deployText;
  assert.ok(deploy, 'expected virtualisation.limaVM._deploy to render');

  assert.match(deploy, /usage: lima-vm-deploy \[REPO\]/);
  assert.match(deploy, /ssh -F "\$sshConfig" "\$remoteHost"/);
  assert.match(deploy, /sshConfig="\$LIMA_HOME\/\$name\/ssh\.config"/);
  assert.match(deploy, /tar --exclude=\.git/);
  assert.match(deploy, /-cf - -C "\$repo" \./);
  assert.match(deploy, /system=fabro-vm$/m);
  assert.match(deploy, /nixos-rebuild switch --sudo --flake '\$scratch#\$system'/);
  assert.match(deploy, /switched guest to '\$system'/);
});

darwinTest('invalid hostnames fail the eval loudly', () => {
  assert.equal(
    failures.invalidHostname,
    true,
    'virtualisation.limaVM.hostname must reject an invalid hostname',
  );
});

darwinTest('extraLimaConfig merges over the rendered keys', () => {
  const rendered = lima.enabled.extraConfig;

  assert.match(rendered.configYaml, /memory: ?['"]?16GiB['"]?/);
  assert.doesNotMatch(rendered.configYaml, /memory: ?['"]?12GiB['"]?/);
});

darwinTest('a custom image can point at a store path without a digest', () => {
  const rendered = lima.enabled.customImage;

  assert.match(
    rendered.configYaml,
    /location: ?['"]?\/nix\/store\/fabro-vm-image\/nixos\.qcow2['"]?/,
  );
  assert.doesNotMatch(rendered.configYaml, /digest:/);
});

darwinTest('non-native image arch under the VZ driver fails the eval', () => {
  assert.equal(
    failures.nonNativeImage,
    true,
    'the VZ driver must reject a foreign-architecture guest image',
  );
});

