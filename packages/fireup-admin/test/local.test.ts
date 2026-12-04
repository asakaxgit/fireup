// End to end against a running `fireup local`: the wrapper aims the clients,
// then every call below is firebase-admin's own. If the aim were wrong these
// would go to Google's cloud and fail on credentials, not pass.
//
// Run via scripts/smoke-local-admin-wrapper.sh, which starts and stops the
// server and exports FIREUP_ADMIN_TEST_HOST / FIREUP_ADMIN_TEST_PROJECT_ID.

import { strict as assert } from 'node:assert';
import { after, before, describe, it } from 'node:test';

import { deleteApp } from 'firebase-admin/app';

import { type FireupApp, initializeFireupApp } from '../dist/index.js';

const host = process.env.FIREUP_ADMIN_TEST_HOST;
const projectId = process.env.FIREUP_ADMIN_TEST_PROJECT_ID;

// Fail rather than skip: a suite that silently does nothing reads as green.
assert.ok(host, 'FIREUP_ADMIN_TEST_HOST must name a running fireup local');
assert.ok(projectId, 'FIREUP_ADMIN_TEST_PROJECT_ID must match its --project-id');

describe('firebase-admin through initializeFireupApp', () => {
  let fireup: FireupApp;

  before(() => {
    fireup = initializeFireupApp({ host, projectId, appName: 'fireup-admin-local-test' });
  });

  after(async () => {
    await deleteApp(fireup.app);
  });

  it('round-trips a Firestore document through the rewritten endpoint alone', async () => {
    // The smoke script unsets every emulator variable, so only the endpoint
    // rewrite can have brought this client here.
    assert.equal(process.env.FIRESTORE_EMULATOR_HOST, undefined);
    const ref = fireup.firestore().doc('fireup-admin/hello');
    await ref.set({ ok: true, n: 1 });
    const snap = await ref.get();
    assert.deepEqual(snap.data(), { ok: true, n: 1 });
    await ref.delete();
    assert.equal((await ref.get()).exists, false);
  });

  it('creates, reads and deletes an Auth user', async () => {
    const auth = fireup.auth();
    const created = await auth.createUser({ email: 'wrapper@example.com', password: 'not-a-secret' });
    const fetched = await auth.getUserByEmail('wrapper@example.com');
    assert.equal(fetched.uid, created.uid);
    await auth.deleteUser(created.uid);
    await assert.rejects(auth.getUser(created.uid), { code: 'auth/user-not-found' });
  });
});
