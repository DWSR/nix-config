'use strict';

const fs = require('node:fs');

let cachedEnvironment;

function fixtureEnvironment() {
  if (cachedEnvironment) return cachedEnvironment;
  const environmentFile = process.env.GIT_MCP_FIXTURE_ENV_FILE;
  if (!environmentFile) {
    throw new Error(
      'GIT_MCP_FIXTURE_ENV_FILE must point at the prebuilt MCP fixture environment '
        + '(build flakes/mcp#checks.<system>.git-mcp-fixture or the root git-mcp check)',
    );
  }
  cachedEnvironment = JSON.parse(fs.readFileSync(environmentFile, 'utf8'));
  return cachedEnvironment;
}

function fixturePath(name) {
  const value = fixtureEnvironment()[name];
  if (!value) {
    throw new Error(`GIT_MCP_FIXTURE_ENV_FILE is missing the ${name} fixture path`);
  }
  return value;
}

module.exports = { fixtureEnvironment, fixturePath };
