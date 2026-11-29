'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const { report, source } = require('./helpers');

// The rules subject is the evaluated sandbox module tree: units, mount list,
// installed tools, image options, shared artifact constructors, and the
// prewarm binding. The root real-guest check and the area fixture both feed
// this file, so a rule change fails in both contexts.
const subject = report();

test('the loader unit is a podman-gated oneshot embedding both store paths', () => {
  const { loader, image, scripts } = subject;
  assert.equal(loader.type, 'oneshot');
  assert.equal(loader.remainAfterExit, true);
  assert.ok(loader.wantedBy.includes('multi-user.target'));
  assert.ok(loader.after.includes('podman.socket'));
  assert.ok(loader.requires.includes('podman.socket'));
  assert.equal(loader.runtimeDirectory, 'fabro-sandbox');
  assert.ok(
    loader.execStart.includes(scripts.loader),
    `ExecStart must invoke the loader script: ${loader.execStart}`,
  );
  assert.ok(
    loader.execStart.includes(image.archiveOutPath),
    `ExecStart must embed the archive store path: ${loader.execStart}`,
  );
  assert.ok(
    loader.execStart.includes(image.digestOutPath),
    `ExecStart must embed the digest store path: ${loader.execStart}`,
  );
});

test('fabro.service is ordered after and wants the loader', () => {
  assert.ok(subject.fabro.after.includes('fabro-sandbox-image-load.service'));
  assert.ok(subject.fabro.wants.includes('fabro-sandbox-image-load.service'));
});

test('the keeper unit re-pins the loaded image against the store prune', () => {
  const { keeper, image, scripts } = subject;
  assert.equal(keeper.type, 'simple');
  assert.equal(keeper.restart, 'always');
  assert.equal(keeper.restartSec, 5);
  assert.ok(keeper.wantedBy.includes('multi-user.target'));
  assert.ok(keeper.after.includes('fabro-sandbox-image-load.service'));
  assert.ok(keeper.requires.includes('fabro-sandbox-image-load.service'));
  assert.ok(
    keeper.execStart.includes(scripts.keeper),
    `ExecStart must invoke the keeper script: ${keeper.execStart}`,
  );
  assert.ok(
    keeper.execStart.includes(image.digestOutPath),
    `ExecStart must embed the digest store path: ${keeper.execStart}`,
  );
});

test('the reconciler unit is a oneshot after fabro.service and the loader', () => {
  const { reconciler, scripts, sopsFabroEnv } = subject;
  assert.equal(reconciler.type, 'oneshot');
  assert.equal(reconciler.remainAfterExit, true);
  assert.ok(reconciler.wantedBy.includes('multi-user.target'));
  assert.ok(reconciler.after.includes('fabro.service'));
  assert.ok(reconciler.after.includes('fabro-sandbox-image-load.service'));
  assert.ok(reconciler.requires.includes('fabro.service'));
  assert.ok(reconciler.requires.includes('fabro-sandbox-image-load.service'));
  assert.equal(reconciler.environmentFile, sopsFabroEnv);
  assert.equal(reconciler.user, null);
  assert.ok(
    reconciler.execStart.includes(scripts.reconciler),
    `ExecStart must invoke the reconciler script: ${reconciler.execStart}`,
  );
});

test('containers.conf mounts the host store read-only and the daemon socket', () => {
  const { mounts } = subject;
  assert.deepEqual(mounts.slice().sort(), [
    'type=bind,source=/nix/store,destination=/nix/store,ro',
    'type=bind,source=/nix/var/nix/daemon-socket,destination=/nix/var/nix/daemon-socket',
    'type=tmpfs,destination=/tmp',
  ].sort());
  const store = mounts.find((entry) => entry.includes('source=/nix/store,'));
  assert.match(store, /,ro$/);
  const daemon = mounts.find((entry) => entry.includes('source=/nix/var/nix/daemon-socket,'));
  assert.doesNotMatch(daemon, /(^|,)(ro|readonly)(,|$)/);
  const tmp = mounts.find((entry) => entry.includes('destination=/tmp'));
  assert.match(tmp, /^type=tmpfs,/);
});

test('the guest installs the smoke and verify executables', () => {
  assert.ok(subject.systemPackageNames.includes('fabro-sandbox-smoke'));
  assert.ok(subject.systemPackageNames.includes('fabro-sandbox-verify'));
});

test('the sandbox image is enabled and pinned to the local name and tag', () => {
  const { image } = subject;
  assert.equal(image.enable, true);
  assert.equal(image.name, 'localhost/fabro-sandbox');
  assert.equal(image.tag, 'latest');
});

test('the image config puts bash on PATH and points nix at the host daemon', () => {
  const { env, cmd, workingDir } = subject.image;
  assert.ok(env.includes('PATH=/bin'), `Env must contain PATH=/bin: ${JSON.stringify(env)}`);
  assert.ok(env.includes('NIX_REMOTE=daemon'));
  assert.ok(env.includes('NIX_CONFIG=experimental-features = nix-command flakes'));
  assert.ok(env.includes('HOME=/tmp'));
  assert.ok(env.includes('XDG_CACHE_HOME=/tmp/nix-cache'));
  assert.ok(env.includes('SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt'));
  assert.deepEqual(cmd, ['/bin/bash']);
  assert.equal(workingDir, '/');
});

test('copyToRoot exposes the tools on /bin, the CA bundle, and /usr/bin/env', () => {
  const { image } = subject;
  assert.ok(
    image.contentNames.some(
      (candidate) => candidate === 'kiro-spec' || candidate.startsWith('kiro-spec-'),
    ),
    `contents must carry kiro-spec: ${JSON.stringify(image.contentNames)}`,
  );
  assert.ok(
    image.copyToRootNames.some(
      (candidate) => candidate === 'kiro-spec' || candidate.startsWith('kiro-spec-'),
    ),
    `copyToRoot must carry kiro-spec: ${JSON.stringify(image.copyToRootNames)}`,
  );
  for (const name of [
    'bash',
    'git',
    'gh',
    'coreutils',
    'findutils',
    'gnugrep',
    'gnused',
    'python3',
    'nix',
    'util-linux',
    'nss-cacert',
    'ripgrep',
    'gawk',
    'jq',
    'curl',
    'kiro-spec',
    'fabro',
    'fabro-sandbox-usr-bin-env',
  ]) {
    assert.ok(
      image.copyToRootNames.some(
        (candidate) => candidate === name || candidate.startsWith(`${name}-`),
      ),
      `copyToRoot must carry ${name}: ${JSON.stringify(image.copyToRootNames)}`,
    );
  }
  assert.equal(image.copyToRootName, 'fabro-sandbox-root');
  assert.ok(image.pathsToLink.includes('/bin'));
  assert.ok(image.pathsToLink.includes('/etc/ssl/certs'));
  assert.ok(image.pathsToLink.includes('/usr/bin'));
  assert.deepEqual([...image.contentNames].sort(), [...image.copyToRootNames].sort());
});

test('the archive is an aarch64-linux OCI image tarball', () => {
  assert.equal(subject.image.archiveSystem, 'aarch64-linux');
  assert.match(subject.image.archiveOutPath, /nix-image-.*\.tar$/);
});

test('the digest derivation reads index.json and writes a sha256 line', () => {
  const { digestBuildCommand } = subject.image;
  assert.match(digestBuildCommand, /tar -xOf .* index\.json/);
  assert.match(digestBuildCommand, /jq -r '\.manifests\[0\]\.digest'/);
  assert.match(digestBuildCommand, /sha256:/);
  assert.match(digestBuildCommand, /"\$out"/);
});

test('the shared artifact constructors bind the image, digest, smoke, and verify', () => {
  const { artifacts, image } = subject;
  assert.equal(artifacts.imageDrvPath, image.archiveDrvPath);
  assert.equal(artifacts.digestDrvPath, image.digestDrvPath);
  assert.equal(artifacts.smokeName, 'fabro-sandbox-smoke');
  assert.equal(artifacts.identity.image, true);
  assert.equal(artifacts.identity.digest, true);
});

test('the standalone builder receives the declared image identity', { skip: subject.image.builderArgs === null }, () => {
  const { builderArgs, name, tag, copyToRootName } = subject.image;
  assert.equal(builderArgs.name, name);
  assert.equal(builderArgs.tag, tag);
  assert.equal(builderArgs.copyToRootName, copyToRootName);
  assert.ok(builderArgs.config.Env.includes('PATH=/bin'));
});

test('the guest prewarm manifest stays in system.extraDependencies', () => {
  assert.equal(subject.extraDependenciesCount, 1);
  const sandbox = source('sandbox.nix');
  assert.match(sandbox, /prewarmFlakeInputs = import \.\/scripts\/fabro-sandbox-prewarm\.nix/);
  assert.match(sandbox, /sources = flakeInputSources;/);
  assert.match(sandbox, /system\.extraDependencies = \[ prewarmFlakeInputs \];/);
});

test('the fabro settings target the default environment', () => {
  assert.match(source('fabro.nix'), /run = \{\s*environment\.id = "default";/);
});

test('the root package selectors resolve to the configured guest artifacts', { skip: subject.packages == null }, () => {
  const { packages, artifacts, image } = subject;
  assert.equal(packages.image, image.archiveOutPath);
  assert.equal(packages.digest, image.digestOutPath);
  assert.equal(packages.smoke, artifacts.smokeOutPath);
  assert.equal(packages.verify, artifacts.verifyOutPath);
  assert.equal(packages.verifyDrvPath, artifacts.verifyDrvPath);
  assert.equal(packages.imageSystem, 'aarch64-linux');
  assert.equal(packages.digestSystem, 'aarch64-linux');
  assert.equal(packages.smokeSystem, 'aarch64-linux');
  assert.equal(packages.verifySystem, 'aarch64-linux');
});

test('the root selectors bind to the guest installed smoke and verify packages', { skip: subject.packages == null }, () => {
  const { packages, systemPackages } = subject;
  const installed = Object.fromEntries(systemPackages.map(({ name, path }) => [name, path]));
  assert.equal(
    installed['fabro-sandbox-smoke'],
    packages.smoke,
    'fabro-sandbox-smoke must resolve to the guest environment.systemPackages smoke script',
  );
  assert.equal(
    installed['fabro-sandbox-verify'],
    packages.verify,
    'fabro-sandbox-verify must resolve to the guest environment.systemPackages verify script',
  );
});
