'use strict';

const fs = require('node:fs');
const test = require('node:test');
const assert = require('node:assert/strict');

const renderPath = process.env.OMLX_SERVICE_RENDER;
const fixturePackage = process.env.OMLX_FIXTURE_PACKAGE;

if (!renderPath) {
  throw new Error('OMLX_SERVICE_RENDER must point at the rendered fixture JSON');
}
if (!fixturePackage) {
  throw new Error('OMLX_FIXTURE_PACKAGE must name the neutral omlx package');
}

const rendered = JSON.parse(fs.readFileSync(renderPath, 'utf8'));

test('fixture renders the area module through the package-set default', () => {
  assert.equal(rendered.default.hasAgent, true);
  assert.equal(rendered.custom.hasAgent, true);
  assert.equal(rendered.disabled.hasAgent, false);
  assert.equal(
    rendered.default.agent.config.ProgramArguments[0],
    `${fixturePackage}/bin/omlx`,
  );
});

test('default configuration registers the launchd agent on loopback port 8000', () => {
  const { hasAgent, agent } = rendered.default;

  assert.equal(hasAgent, true);
  assert.equal(agent.enable, true);

  const { config } = agent;
  assert.equal(config.Label, 'dev.dwsr.omlx');
  assert.match(config.ProgramArguments[0], /\/bin\/omlx$/);
  assert.deepEqual(
    config.ProgramArguments.slice(1),
    ['serve', '--host', '127.0.0.1', '--port', '8000'],
  );
  assert.equal(config.RunAtLoad, true);
  assert.equal(config.KeepAlive, true);
  assert.equal(
    config.StandardOutPath,
    '/Users/omlx-test/Library/Logs/omlx/omlx.log',
  );
  assert.equal(
    config.StandardErrorPath,
    '/Users/omlx-test/Library/Logs/omlx/omlx.error.log',
  );
});

test('custom configuration reflects host, port, and extra arguments', () => {
  const { hasAgent, agent } = rendered.custom;

  assert.equal(hasAgent, true);

  const { config } = agent;
  assert.match(config.ProgramArguments[0], /\/bin\/omlx$/);
  assert.deepEqual(
    config.ProgramArguments.slice(1),
    [
      'serve',
      '--host',
      '0.0.0.0',
      '--port',
      '9000',
      '--verbose',
      '--model',
      'example',
    ],
  );
});

test('disabled configuration registers no launchd agent', () => {
  const { hasAgent, agent, activation } = rendered.disabled;

  assert.equal(hasAgent, false);
  assert.equal(agent, null);
  assert.equal(activation, null);
});

test('enabled configuration creates the log directory before the agent starts', () => {
  const { activation } = rendered.default;

  assert.ok(activation, 'expected home.activation.omlxLogDir to be present');
  assert.deepEqual(activation.after, ['writeBoundary']);
  assert.match(
    activation.data,
    /mkdir -p "\/Users\/omlx-test\/Library\/Logs\/omlx"/,
  );
});
