'use strict';

const fs = require('node:fs');
const test = require('node:test');
const assert = require('node:assert/strict');

const render = JSON.parse(fs.readFileSync(process.env.LIMA_PERSONAL_RENDER, 'utf8'));

test('personal host enables builder resources', () => {
  const { builder, macGuestPackage } = render;
  assert.deepEqual(
    [builder.enable, builder.name, builder.guestSystem, builder.cpus, builder.memory, builder.disk],
    [true, 'linux-builder', 'linux-builder', 4, '8GiB', '128GiB'],
  );
  assert.equal(builder.packageName, 'lima-2.3.0-beta.1');
  assert.equal(builder.packageDrvPath, macGuestPackage.drvPath);
});
