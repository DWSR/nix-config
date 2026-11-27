'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const rendered = JSON.parse(process.env.GIT_CLONE_ISOLATION_HM_RENDER ?? 'null');

test('enabled Home Manager module installs the git-cache-clone wrapper and default paths', () => {
  assert.ok(rendered, 'the check provides the local Home Manager fixture render');
  const host = rendered.enabled;

  assert.equal(host.enabled, true, 'fixture enables programs.git-clone-isolation');
  assert.equal(host.packageInHomePackages, true, 'fixture installs git-cache-clone wrapper');
  assert.equal(host.cacheRoot, host.expectedCacheRoot, 'cacheRoot derives from xdg.stateHome');
  assert.equal(host.cloneRoot, host.expectedCloneRoot, 'cloneRoot derives from home.homeDirectory');
  assert.equal(host.defaultBranch, 'main', 'default branch is main');
});

test('disabled Home Manager module omits git-clone-isolation wrapper package', () => {
  assert.ok(rendered, 'the check provides the local Home Manager fixture render');
  const host = rendered.disabled;

  assert.equal(host.enabled, false);
  assert.equal(host.packageInHomePackages, false);
});
