'use strict';

const fs = require('node:fs');
const path = require('node:path');

// The area flake root. The check derivation passes its own store path so the
// same assertions read the moved modules and scripts in both the area fixture
// and the root real-guest check.
const areaRoot = process.env.SANDBOX_AREA_ROOT || path.resolve(__dirname, '../..');

function report() {
  const reportPath = process.env.SANDBOX_REPORT;
  if (!reportPath) {
    throw new Error('SANDBOX_REPORT must point at the evaluated subject report');
  }
  return JSON.parse(fs.readFileSync(reportPath, 'utf8'));
}

function source(relativePath) {
  return fs.readFileSync(path.join(areaRoot, relativePath), 'utf8');
}

// A `writeShellApplication` source embeds its rendered shell body in
// `text = ''...'';`. Return only that body so behavioural assertions ignore
// the surrounding Nix and the file's header comments.
function shellText(moduleSource) {
  const marker = "text = ''";
  const start = moduleSource.indexOf(marker);
  if (start === -1) {
    throw new Error('script must define a writeShellApplication text block');
  }
  const bodyStart = start + marker.length;
  const end = moduleSource.indexOf("'';", bodyStart);
  if (end === -1) {
    throw new Error("script text block must be terminated with '';");
  }
  return moduleSource.slice(bodyStart, end);
}

module.exports = {
  areaRoot,
  report,
  shellText,
  source,
};
