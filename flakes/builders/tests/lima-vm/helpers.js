'use strict';

const fs = require('node:fs');

const render = JSON.parse(fs.readFileSync(process.env.LIMA_VM_FIXTURE, 'utf8'));

function hydrate(value) {
  if (value === null || typeof value !== 'object') return value;
  const result = Array.isArray(value) ? [] : {};
  for (const [key, entry] of Object.entries(value)) {
    if (key.endsWith('Path') && key !== 'StandardOutPath' && key !== 'StandardErrorPath') {
      result[key.slice(0, -4)] = entry === null ? null : fs.readFileSync(entry, 'utf8');
    } else {
      result[key] = hydrate(entry);
    }
  }
  return result;
}

const lima = {
  disabled: hydrate(render.lima.disabled),
  enabled: render.lima.enabled === null ? null :
    Object.fromEntries(Object.entries(render.lima.enabled).map(([name, value]) => [name, hydrate(value)])),
};

const builder = hydrate(render.builder);

module.exports = {
  builder,
  builderGuestFailure: render.builderGuestFailure,
  failures: render.failures,
  lima,
  platformGate: render.platformGate,
};
