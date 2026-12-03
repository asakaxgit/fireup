// Unit tests for the wiring alone: no server, no network. What the Admin SDK
// then does with the variables is test/local.test.ts's job.

import { strict as assert } from 'node:assert';
import { afterEach, beforeEach, describe, it } from 'node:test';

import { deleteApp, getApps } from 'firebase-admin/app';

import {
  DEFAULT_FIREUP_HOST,
  FIREUP_EMULATOR_ENV_VARS,
  applyFireupEmulatorEnv,
  fireupEmulatorEnv,
  initializeFireupApp,
} from '../dist/index.js';

describe('fireupEmulatorEnv', () => {
  it('defaults every variable to the default port', () => {
    assert.deepEqual(fireupEmulatorEnv(), {
      FIRESTORE_EMULATOR_HOST: '127.0.0.1:4589',
      FIREBASE_AUTH_EMULATOR_HOST: '127.0.0.1:4589',
      DATASTORE_EMULATOR_HOST: '127.0.0.1:4589',
    });
  });

  it('accepts a name, an IPv4 and a bracketed IPv6 host', () => {
    for (const host of ['localhost:8080', '10.0.0.2:4589', '[::1]:4589', 'fireup-local:65535']) {
      assert.equal(fireupEmulatorEnv(host).FIRESTORE_EMULATOR_HOST, host);
    }
  });

  it('rejects a scheme, a missing port and an out-of-range port', () => {
    for (const host of ['http://127.0.0.1:4589', '127.0.0.1', '127.0.0.1:0', '127.0.0.1:65536', '', ':4589', '::1:4589']) {
      assert.throws(() => fireupEmulatorEnv(host), /host must be "host:port"/, host);
    }
  });

  it('rejects URL delimiters and userinfo that would retarget the Auth URL', () => {
    for (const host of [
      'localhost?x:4589',
      'localhost#x:4589',
      'localhost\\x:4589',
      'user@localhost:4589',
      'user:pw@localhost:4589',
      'localhost%2F:4589',
      'local host:4589',
    ]) {
      assert.throws(() => fireupEmulatorEnv(host), /host must be "host:port"/, host);
    }
  });
});

describe('applyFireupEmulatorEnv', () => {
  it('writes all three variables and leaves the rest of env alone', () => {
    const env = { PATH: '/bin' };
    applyFireupEmulatorEnv('127.0.0.1:5000', env);
    assert.deepEqual(env, {
      PATH: '/bin',
      FIRESTORE_EMULATOR_HOST: '127.0.0.1:5000',
      FIREBASE_AUTH_EMULATOR_HOST: '127.0.0.1:5000',
      DATASTORE_EMULATOR_HOST: '127.0.0.1:5000',
    });
  });

  it('accepts variables that already name the same host, or are empty', () => {
    const env = { FIRESTORE_EMULATOR_HOST: DEFAULT_FIREUP_HOST, FIREBASE_AUTH_EMULATOR_HOST: '' };
    applyFireupEmulatorEnv(DEFAULT_FIREUP_HOST, env);
    assert.equal(env.FIREBASE_AUTH_EMULATOR_HOST, DEFAULT_FIREUP_HOST);
  });

  it('refuses a variable aimed elsewhere and writes nothing', () => {
    // The Auth variable still points at Google's emulator; Firestore is unset.
    // A half-switched process is the failure being prevented.
    const env = { FIREBASE_AUTH_EMULATOR_HOST: 'localhost:9099' };
    assert.throws(
      () => applyFireupEmulatorEnv(DEFAULT_FIREUP_HOST, env),
      /FIREBASE_AUTH_EMULATOR_HOST is already "localhost:9099"/,
    );
    assert.deepEqual(env, { FIREBASE_AUTH_EMULATOR_HOST: 'localhost:9099' });
  });
});

describe('initializeFireupApp', () => {
  let saved: Record<string, string | undefined>;

  beforeEach(() => {
    saved = Object.fromEntries(FIREUP_EMULATOR_ENV_VARS.map((name) => [name, process.env[name]]));
    for (const name of FIREUP_EMULATOR_ENV_VARS) {
      delete process.env[name];
    }
  });

  afterEach(async () => {
    await Promise.all(getApps().map((app) => deleteApp(app)));
    for (const [name, value] of Object.entries(saved)) {
      if (value === undefined) {
        delete process.env[name];
      } else {
        process.env[name] = value;
      }
    }
  });

  it('sets the variables and initializes the default app with the default project', () => {
    const app = initializeFireupApp();
    assert.equal(app.name, '[DEFAULT]');
    assert.equal(app.options.projectId, 'fireup-local');
    for (const name of FIREUP_EMULATOR_ENV_VARS) {
      assert.equal(process.env[name], DEFAULT_FIREUP_HOST);
    }
  });

  it('passes the host, project id and app name through', () => {
    const app = initializeFireupApp({ host: 'localhost:7000', projectId: 'my-project', appName: 'local' });
    assert.equal(app.name, 'local');
    assert.equal(app.options.projectId, 'my-project');
    assert.equal(process.env.FIRESTORE_EMULATOR_HOST, 'localhost:7000');
  });

  it('initializes nothing when the environment conflicts', () => {
    process.env.FIRESTORE_EMULATOR_HOST = 'localhost:8080';
    assert.throws(() => initializeFireupApp(), /FIRESTORE_EMULATOR_HOST is already/);
    assert.equal(getApps().length, 0);
  });

  it('rejects an empty project id before touching the environment', () => {
    assert.throws(() => initializeFireupApp({ projectId: '' }), /projectId must not be empty/);
    assert.equal(process.env.FIRESTORE_EMULATOR_HOST, undefined);
  });
});
