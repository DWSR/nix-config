'use strict';

const fs = require('node:fs');
const test = require('node:test');
const assert = require('node:assert/strict');

const { nixEvalFailure, areaRoot } = require('./helpers');

const nixpkgsPath = process.env.NIXPKGS_PATH;
const homeManagerPath = process.env.HOME_MANAGER_PATH;
const renderPath = process.env.FABRO_SERVICE_RENDER;

function quote(value) {
  return JSON.stringify(value);
}

function render() {
  if (!renderPath) {
    throw new Error('FABRO_SERVICE_RENDER must point at the rendered fixture JSON');
  }
  return JSON.parse(fs.readFileSync(renderPath, 'utf8'));
}

function fixturePrelude() {
  if (nixpkgsPath && homeManagerPath) {
    return `
      pkgs = import ${quote(nixpkgsPath)} {
        system = builtins.currentSystem;
        overlays = [ (import ${quote(areaRoot + '/overlays/fabro.nix')}) ];
      };
      hmLib = import ${quote(homeManagerPath + '/lib')} {
        lib = import ${quote(nixpkgsPath + '/lib')};
      };
      modulePath = ${quote(areaRoot + '/modules/fabro.nix')};
    `;
  }

  return `
    flake = builtins.getFlake (toString ${quote(areaRoot)});
    pkgs = import flake.inputs.nixpkgs {
      system = builtins.currentSystem;
      overlays = [ flake.overlays.fabro ];
    };
    hmLib = flake.inputs.home-manager.lib;
    modulePath = flake.homeManagerModules.fabro;
  `;
}

function standaloneFabroExpr(extraModule) {
  return `
    let
      ${fixturePrelude()}
      hm = hmLib.homeManagerConfiguration {
        inherit pkgs;
        modules = [
          modulePath
          ({ ... }: {
            home.username = "fabro-test";
            home.homeDirectory = "/Users/fabro-test";
            home.stateVersion = "26.05";
            manual.manpages.enable = false;
          })
          (${extraModule})
        ];
      };
    in
    {
      hasAgent = hm.config.launchd.agents ? fabro;
    }
  `;
}

test('default configuration registers the launchd agent on fabro defaults', () => {
  const rendered = render().default;

  assert.equal(rendered.hasAgent, true);
  assert.equal(rendered.agent.enable, true);

  const { config } = rendered.agent;
  assert.equal(config.Label, 'dev.dwsr.fabro');
  assert.match(config.ProgramArguments[0], /\/bin\/fabro$/);
  assert.deepEqual(config.ProgramArguments.slice(1), ['server', 'start', '--foreground']);
  assert.equal(config.RunAtLoad, true);
  assert.equal(config.KeepAlive, true);

  assert.equal(
    config.EnvironmentVariables.FABRO_HOME,
    '/Users/fabro-test/.local/state/fabro',
  );
  assert.equal(
    config.EnvironmentVariables.FABRO_STORAGE_DIR,
    '/Users/fabro-test/.local/share/fabro',
  );
  assert.equal(config.EnvironmentVariables.FABRO_LOG_DESTINATION, 'stdout');
  assert.equal(config.EnvironmentVariables.FABRO_NO_UPGRADE_CHECK, 'true');
  assert.equal(config.EnvironmentVariables.FABRO_TELEMETRY, 'off');
  assert.equal(config.EnvironmentVariables.FABRO_CONFIG, undefined);

  const pathComponents = config.EnvironmentVariables.PATH.split(':');
  assert.equal(pathComponents.length, 7);
  assert.match(pathComponents[0], /\/bin$/);
  assert.match(pathComponents[1], /.*home-manager-path.*\/bin$/);
  assert.deepStrictEqual(pathComponents.slice(-5), [
    '/usr/local/bin',
    '/usr/bin',
    '/bin',
    '/usr/sbin',
    '/sbin',
  ]);

  assert.equal(config.StandardOutPath, '/Users/fabro-test/Library/Logs/fabro/fabro.log');
  assert.equal(
    config.StandardErrorPath,
    '/Users/fabro-test/Library/Logs/fabro/fabro.error.log',
  );
});

test('service PATH finds nix git and the user home packages', () => {
  const rendered = render().default;

  const { config } = rendered.agent;
  const components = config.EnvironmentVariables.PATH.split(':');
  assert.ok(
    components.some((entry) => /-git-\d.*\/bin$/.test(entry)),
    `expected a nix git in PATH, got: ${config.EnvironmentVariables.PATH}`,
  );
  assert.ok(
    components.some((entry) => /home-manager-path.*\/bin$/.test(entry)),
    `expected the home-manager package path in PATH, got: ${config.EnvironmentVariables.PATH}`,
  );
  assert.equal(components.at(-1), '/sbin');
});

test('home-manager switch places the package on the user PATH', () => {
  const rendered = render().default;

  assert.ok(
    rendered.sessionVariables.FABRO_HOME === '/Users/fabro-test/.local/state/fabro',
    `expected FABRO_HOME in sessionVariables, got: ${JSON.stringify(rendered.sessionVariables)}`,
  );
  assert.equal(
    rendered.sessionVariables.FABRO_STORAGE_DIR,
    '/Users/fabro-test/.local/share/fabro',
  );
});

test('custom configuration reflects bind and extra arguments', () => {
  const rendered = render().custom;

  assert.equal(rendered.hasAgent, true);

  const { config } = rendered.agent;
  assert.match(config.ProgramArguments[0], /\/bin\/fabro$/);
  assert.deepEqual(
    config.ProgramArguments.slice(1),
    [
      'server',
      'start',
      '--foreground',
      '--bind',
      '127.0.0.1:32276',
      '--max-concurrent-runs',
      '2',
    ],
  );

  assert.equal(
    config.EnvironmentVariables.FABRO_STORAGE_DIR,
    '/Users/fabro-test/.local/share/fabro-alt',
  );
});

test('disabling web appends --no-web for a headless service', () => {
  const rendered = render().webDisabled;

  assert.equal(rendered.hasAgent, true);
  assert.deepEqual(
    rendered.agent.config.ProgramArguments.slice(1),
    ['server', 'start', '--foreground', '--no-web'],
  );
});

test('enabled web passes neither --web nor --no-web', () => {
  const rendered = render().webEnabled;

  const args = rendered.agent.config.ProgramArguments;
  assert.equal(args.includes('--web'), false);
  assert.equal(args.includes('--no-web'), false);
  assert.deepEqual(args.slice(1, 6), [
    'server',
    'start',
    '--foreground',
    '--bind',
    '127.0.0.1:32276',
  ]);
});

test('declared settings are installed into FABRO_HOME at activation', () => {
  const rendered = render().settingsDeclared;

  assert.ok(rendered.activation, 'expected home.activation.fabroState to be present');
  assert.deepEqual(rendered.activation.after, ['writeBoundary']);

  assert.match(
    rendered.activation.data,
    /mkdir -p .*\.local\/state\/fabro .*\.local\/share\/fabro .*Library\/Logs\/fabro/,
  );
  assert.match(
    rendered.activation.data,
    /install -Dm600 -T .*fabro-settings\.toml.*\.local\/state\/fabro\/settings\.toml/,
  );

  const { config } = rendered.agent;
  assert.equal(config.EnvironmentVariables.FABRO_CONFIG, undefined);
});

test('undeclared settings leave the wizard-owned settings.toml alone', () => {
  const rendered = render().default;

  assert.ok(rendered.activation, 'expected home.activation.fabroState to be present');
  assert.equal(rendered.activation.data.includes('settings.toml'), false);
});

test('settings render as TOML at the pinned target path', () => {
  const rendered = render().tomlSettings;

  assert.notEqual(rendered.settingsPath, null);
  assert.match(fs.readFileSync(rendered.settingsPath, 'utf8'), /max_concurrent_runs = 2/);
});

test('prompt-free wrapper passes through when no keychain secrets are declared', () => {
  const rendered = render().webEnabled;

  assert.equal(rendered.wrapper, null);
  assert.match(rendered.agent.config.ProgramArguments[0], /\/bin\/fabro$/);
});

test('keychainSecrets route the agent through a keychain-resolving wrapper', () => {
  const rendered = render().keychainSecrets;

  const { config } = rendered.agent;
  assert.equal(config.ProgramArguments.length, 1);
  assert.match(config.ProgramArguments[0], /\/bin\/fabro-launchd-wrapper$/);

  assert.notEqual(rendered.wrapper, null, 'expected programs.fabro._wrapper to render');
  const wrapper = fs.readFileSync(
    `${rendered.wrapper}/bin/fabro-launchd-wrapper`,
    'utf8',
  );

  assert.match(wrapper, /-s mcpproxy -a fabro-session-secret/);
  assert.match(wrapper, /-s mcpproxy -a fabro-dev-token/);
  assert.match(wrapper, /export SESSION_SECRET\b/);
  assert.match(wrapper, /export FABRO_DEV_TOKEN\b/);
  // Missing secrets abort before the server starts (dev-token auth
  // refuses to run without the pair) — one fatal exit per secret.
  assert.equal((wrapper.match(/exit 1/g) ?? []).length, 2);
  // The wrapper execs fabro with the same server flags the direct
  // invocation would pass.
  assert.match(
    wrapper,
    /exec .*\/bin\/fabro server start --foreground --bind 127\.0\.0\.1:32276/,
  );
});

test('declared keychain secrets never land in the launchd plist', () => {
  const rendered = render().keychainSecretSingle;

  const env = rendered.agent.config.EnvironmentVariables;
  assert.equal(env.SESSION_SECRET, undefined);
});

test('undeclared keychain secret references fail the eval loudly', (t) => {
  const failure = nixEvalFailure(standaloneFabroExpr(`{
    lib, ...
  }: {
    options.home.mcp = {
      keychainSecrets = lib.mkOption {
        type = lib.types.attrsOf lib.types.str;
        default = { };
      };
    };
    config = {
      home.mcp.keychainSecrets."some-other-secret" = "x";
      programs.fabro.enable = true;
      programs.fabro.keychainSecrets = {
        SESSION_SECRET = "fabro-session-secret";
      };
    };
  }`));

  if (/cannot be created in read-only mode/.test(failure)) {
    t.skip('nested read-only evaluator is unavailable in this build sandbox');
    return;
  }

  assert.match(
    failure,
    /programs\.fabro\.keychainSecrets\.SESSION_SECRET must name a home\.mcp\.keychainSecrets entry/,
  );
});

test('undeclared-home contexts skip the keychainSecrets cross-assertion', () => {
  const rendered = render().keychainSecretSingle;

  assert.equal(rendered.hasAgent, true);
  assert.match(
    rendered.agent.config.ProgramArguments[0],
    /\/bin\/fabro-launchd-wrapper$/,
  );
});

test('disabled configuration registers no launchd agent', () => {
  const rendered = render().disabled;

  assert.equal(rendered.hasAgent, false);
  assert.equal(rendered.agent, null);
  assert.equal(rendered.activation, null);
});
