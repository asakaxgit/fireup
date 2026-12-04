// Unit tests for the wiring alone: no Fireup server. What firebase-admin then
// does against a real one is test/local.test.ts's job.

import { strict as assert } from 'node:assert';
import { once } from 'node:events';
import { createServer } from 'node:http2';
import { afterEach, beforeEach, describe, it } from 'node:test';

import { deleteApp, getApps } from 'firebase-admin/app';
import { getFirestore } from 'firebase-admin/firestore';

import { DEFAULT_FIREUP_HOST, initializeFireupApp } from '../dist/index.js';

const EMULATOR_ENV_VARS = ['FIRESTORE_EMULATOR_HOST', 'FIREBASE_AUTH_EMULATOR_HOST'] as const;

let saved: Record<string, string | undefined>;

beforeEach(() => {
  saved = Object.fromEntries(EMULATOR_ENV_VARS.map((name) => [name, process.env[name]]));
  for (const name of EMULATOR_ENV_VARS) {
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

describe('initializeFireupApp', () => {
  it('initializes the default app with the default project and host', () => {
    const fireup = initializeFireupApp();
    assert.equal(fireup.app.name, '[DEFAULT]');
    assert.equal(fireup.app.options.projectId, 'fireup-local');
    assert.equal(fireup.host, DEFAULT_FIREUP_HOST);
  });

  it('passes the host, project id and app name through', () => {
    const fireup = initializeFireupApp({ host: 'localhost:7000', projectId: 'my-project', appName: 'local' });
    assert.equal(fireup.app.name, 'local');
    assert.equal(fireup.app.options.projectId, 'my-project');
    assert.equal(fireup.host, 'localhost:7000');
  });

  it('sets no environment variable', () => {
    initializeFireupApp();
    for (const name of EMULATOR_ENV_VARS) {
      assert.equal(process.env[name], undefined, name);
    }
  });

  it('accepts a name, an IPv4 and a bracketed IPv6 host', () => {
    for (const host of ['localhost:8080', '10.0.0.2:4589', '[::1]:4589', 'fireup-local:65535']) {
      assert.equal(initializeFireupApp({ host, appName: host }).host, host);
    }
  });

  it('rejects a scheme, a missing port and an out-of-range port, and initializes nothing', () => {
    for (const host of ['http://127.0.0.1:4589', '127.0.0.1', '127.0.0.1:0', '127.0.0.1:65536', '', ':4589', '::1:4589']) {
      assert.throws(() => initializeFireupApp({ host }), /host must be "host:port"/, host);
    }
    assert.equal(getApps().length, 0);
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
      assert.throws(() => initializeFireupApp({ host }), /host must be "host:port"/, host);
    }
  });

  it('rejects an empty project id', () => {
    assert.throws(() => initializeFireupApp({ projectId: '' }), /projectId must not be empty/);
    assert.equal(getApps().length, 0);
  });
});

describe('firestore()', () => {
  it("sends plain-text gRPC to the given host, not Google's, and sets no variable", async () => {
    // A plain-text HTTP/2 stub stands in for Fireup. It records each call and
    // answers PERMISSION_DENIED, so `get()` settles after the client's own few
    // stream retries.
    const seen: { path: unknown; authorization: unknown }[] = [];
    const server = createServer();
    server.on('stream', (stream, headers) => {
      seen.push({ path: headers[':path'], authorization: headers.authorization });
      stream.respond(
        { ':status': 200, 'content-type': 'application/grpc', 'grpc-status': '7', 'grpc-message': 'stub' },
        { endStream: true },
      );
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    const address = server.address();
    assert.ok(address !== null && typeof address === 'object');
    try {
      const db = initializeFireupApp({ host: `127.0.0.1:${address.port}` }).firestore();
      await assert.rejects(db.doc('fireup-admin/probe').get(), { code: 7 });
      assert.ok(seen.length > 0);
      for (const call of seen) {
        assert.deepEqual(call, { path: '/google.firestore.v1.Firestore/BatchGetDocuments', authorization: 'Bearer owner' });
      }
      assert.equal(process.env.FIRESTORE_EMULATOR_HOST, undefined);
    } finally {
      server.close();
    }
  });

  it("is firebase-admin's own cached client, aimed once", () => {
    const fireup = initializeFireupApp();
    const db = fireup.firestore();
    assert.equal(fireup.firestore(), db);
    assert.equal(getFirestore(fireup.app), db);
    assert.notEqual(fireup.firestore('other'), db);
  });

  it('accepts FIRESTORE_EMULATOR_HOST naming the same host', () => {
    process.env.FIRESTORE_EMULATOR_HOST = DEFAULT_FIREUP_HOST;
    assert.doesNotThrow(() => initializeFireupApp().firestore());
  });

  it('refuses FIRESTORE_EMULATOR_HOST aimed elsewhere, which would win over the rewrite', () => {
    process.env.FIRESTORE_EMULATOR_HOST = 'localhost:8080';
    assert.throws(
      () => initializeFireupApp().firestore(),
      /FIRESTORE_EMULATOR_HOST is "localhost:8080", which would override "127.0.0.1:4589"/,
    );
  });
});

describe('auth()', () => {
  it('sets FIREBASE_AUTH_EMULATOR_HOST, the only switch Admin Auth has', () => {
    const fireup = initializeFireupApp({ host: 'localhost:7000' });
    assert.equal(process.env.FIREBASE_AUTH_EMULATOR_HOST, undefined);
    fireup.auth();
    assert.equal(process.env.FIREBASE_AUTH_EMULATOR_HOST, 'localhost:7000');
  });

  it('refuses a variable aimed elsewhere and leaves it as it was', () => {
    // Still pointed at Google's Auth emulator: a half-switched process is the
    // failure being prevented.
    process.env.FIREBASE_AUTH_EMULATOR_HOST = 'localhost:9099';
    assert.throws(() => initializeFireupApp().auth(), /FIREBASE_AUTH_EMULATOR_HOST is "localhost:9099"/);
    assert.equal(process.env.FIREBASE_AUTH_EMULATOR_HOST, 'localhost:9099');
  });
});
