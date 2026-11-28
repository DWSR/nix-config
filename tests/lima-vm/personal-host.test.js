'use strict';

const fs = require('node:fs');
const test = require('node:test');
const assert = require('node:assert/strict');

const render = JSON.parse(fs.readFileSync(process.env.LIMA_PERSONAL_RENDER, 'utf8'));

test('personal host enables builder resources without changing its Fabro Lima instance', () => {
  const { builder, deployNotNull, fabro, macGuestPackage, supervisorNotNull } = render;
  assert.deepEqual([deployNotNull, supervisorNotNull], [true, true]);
  assert.deepEqual([builder.enable, builder.name, builder.guestSystem, builder.cpus, builder.memory, builder.disk], [true, 'linux-builder', 'linux-builder', 4, '8GiB', '128GiB']);
  assert.deepEqual([fabro.enable, fabro.name, fabro.hostname, fabro.guestSystem, fabro.cpus, fabro.memory, fabro.disk], [true, 'fabro', 'fabro', 'fabro-vm', 8, '12GiB', '128GiB']);
  assert.deepEqual(fabro.mounts, [{ location: '~/.local/state/fabro', mountPoint: '/var/lib/fabro', writable: true }]);
  assert.deepEqual(fabro._mountTags, [{ mountPoint: '/var/lib/fabro', tag: 'lima-d479868a8ddc8da2' }]);
  assert.deepEqual([builder.packageName, fabro.packageName], ['lima-2.3.0-beta.1', 'lima-2.3.0-beta.1']);
  assert.deepEqual([builder.packageDrvPath, fabro.packageDrvPath], [macGuestPackage.drvPath, macGuestPackage.drvPath]);
  assert.deepEqual([fabro.agent.label, fabro.agent.limaHome], ['dev.dwsr.lima-fabro', '/Users/brandonmcnama/.local/state/lima']);
  assert.match(fabro.agent.programArgument, /lima-fabro-supervisor$/);
});
