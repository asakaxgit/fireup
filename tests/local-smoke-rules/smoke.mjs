// Security Rules smoke test for `fireup local`, driven by Google's own
// unit-testing library.
//
// tests/local_security_rules_enforcement_tests.rs asserts what the server does
// with a credential and a ruleset. This asserts that @firebase/rules-unit-testing
// (Apache-2.0) agrees — that the workflow its docs teach works unchanged:
// `initializeTestEnvironment` loads the rules, `authenticatedContext` and
// `unauthenticatedContext` hand out clients, `withSecurityRulesDisabled` seeds
// data, and `assertSucceeds` / `assertFails` read the outcome. Every request,
// token and error mapping below is the library's and the `firebase` SDK's own.
//
// Two departures from the library's docs, both because of gaps the fidelity
// matrix lists, and both checked at the end so the day they close is noticed:
//
//   * Writes go through `runTransaction`, not `setDoc` / `updateDoc` /
//     `deleteDoc`. The web SDK sends those over the streaming `Write` RPC,
//     which fireup local refuses, and the SDK retries that refusal forever —
//     the test hangs rather than fails. A transaction commits through `Commit`.
//   * Each run uses its own project id instead of `clearFirestore()`, whose
//     endpoint fireup local does not serve.
//
// Run it via scripts/smoke-local-rules.sh, which starts and stops the server.
// Assumes FIRESTORE_EMULATOR_HOST is already exported.

import { strict as assert } from 'node:assert'

import { assertFails, assertSucceeds, initializeTestEnvironment } from '@firebase/rules-unit-testing'
import {
  collection,
  doc,
  getDoc,
  getDocs,
  limit,
  onSnapshot,
  query,
  runTransaction,
  serverTimestamp,
  Timestamp,
  where,
} from 'firebase/firestore'

const [host, port] = (process.env.FIRESTORE_EMULATOR_HOST ?? '').split(':')
if (!host || !port) {
  console.error('FIRESTORE_EMULATOR_HOST must be set to host:port')
  process.exit(2)
}

// Fresh per run: nothing is left over from a previous one, without
// `clearFirestore()`. `demo-` is the prefix the Firebase docs reserve for
// projects that exist only locally.
const PROJECT_ID = `demo-rules-smoke-${Date.now()}`

const RULES = `
rules_version = '2';
service cloud.firestore {
  match /databases/{database}/documents {
    function signedIn() {
      return request.auth != null;
    }
    function isOwner(uid) {
      return signedIn() && request.auth.uid == uid;
    }

    match /users/{uid} {
      allow get: if isOwner(uid);
      allow create: if isOwner(uid)
        && request.resource.data.keys().hasOnly(['name', 'role'])
        && request.resource.data.name is string
        && request.resource.data.name.size() <= 20
        && request.resource.data.role == 'member';
      allow update: if isOwner(uid) && request.resource.data.role == resource.data.role;
      allow delete: if false;
    }

    match /posts/{post} {
      allow read: if resource.data.published == true
        || (signedIn() && resource.data.author == request.auth.uid);
      allow create: if signedIn()
        && request.resource.data.author == request.auth.uid
        && request.resource.data.createdAt == request.time;
    }

    match /admin/{path=**} {
      allow read, write: if request.auth.token.admin == true;
    }

    match /rooms/{room} {
      allow get: if signedIn()
        && exists(/databases/$(database)/documents/rooms/$(room)/members/$(request.auth.uid));
    }

    // Deferred: request.query is an error here, so this denies.
    match /bounded/{doc} {
      allow list: if request.query.limit <= 10;
    }
  }
}
`

const checks = []

const check = async (name, fn) => {
  try {
    await fn()
    checks.push({ name, ok: true })
    console.log(`  ok   ${name}`)
  } catch (error) {
    checks.push({ name, ok: false, error })
    console.log(`  FAIL ${name}`)
    console.log(`       ${error?.message ?? error}`)
  }
}

const write = (db, path, data) => runTransaction(db, async (tx) => tx.set(doc(db, path), data))
const update = (db, path, data) => runTransaction(db, async (tx) => tx.update(doc(db, path), data))
const remove = (db, path) => runTransaction(db, async (tx) => tx.delete(doc(db, path)))

/// The first server-confirmed snapshot, or the error, a listener on `ref`
/// produces. A client that has read `ref` before gets a cached snapshot first,
/// before the server has ruled on the listen; skip it. Metadata changes are
/// on so the confirmed snapshot still arrives when its data is the same.
const firstEvent = (ref) =>
  new Promise((resolve) => {
    const unsubscribe = onSnapshot(
      ref,
      { includeMetadataChanges: true },
      (snapshot) => {
        if (snapshot.metadata.fromCache) return
        unsubscribe()
        resolve({ snapshot })
      },
      (error) => resolve({ error }),
    )
  })

const main = async () => {
  console.log(`==> project ${PROJECT_ID} on ${host}:${port}`)

  await check('a ruleset that does not parse is refused with its position', async () => {
    await assert.rejects(
      initializeTestEnvironment({
        projectId: `${PROJECT_ID}-bad`,
        firestore: { host, port: Number(port), rules: "service cloud.firestore { match /x { allow reed; } }" },
      }),
      (error) => {
        assert.match(error.message, /rules\.files\[0\]:\d+:\d+/)
        return true
      },
    )
  })

  const env = await initializeTestEnvironment({
    projectId: PROJECT_ID,
    firestore: { host, port: Number(port), rules: RULES },
  })

  try {
    const alice = env.authenticatedContext('alice').firestore()
    const bob = env.authenticatedContext('bob').firestore()
    const carol = env.authenticatedContext('carol').firestore()
    const root = env.authenticatedContext('root', { admin: true }).firestore()
    const anon = env.unauthenticatedContext().firestore()

    await check('withSecurityRulesDisabled seeds past the rules', async () => {
      await env.withSecurityRulesDisabled(async (context) => {
        const db = context.firestore()
        await assertSucceeds(write(db, 'users/alice', { name: 'Alice', role: 'member' }))
        await assertSucceeds(write(db, 'posts/public', { author: 'alice', published: true }))
        await assertSucceeds(write(db, 'posts/draft', { author: 'alice', published: false }))
        await assertSucceeds(write(db, 'admin/config/flags/beta', { on: true }))
        await assertSucceeds(write(db, 'rooms/lobby', { topic: 'hello' }))
        await assertSucceeds(write(db, 'rooms/lobby/members/alice', {}))
        await assertSucceeds(write(db, 'bounded/one', { n: 1 }))
        // And reads what no rule allows.
        await assertSucceeds(getDoc(doc(db, 'rooms/lobby/members/alice')))
      })
    })

    await check('get: the owner reads their profile, nobody else does', async () => {
      await assertSucceeds(getDoc(doc(alice, 'users/alice')))
      await assertFails(getDoc(doc(bob, 'users/alice')))
      await assertFails(getDoc(doc(anon, 'users/alice')))
    })

    await check('get: a document that does not exist is still checked', async () => {
      await assertSucceeds(getDoc(doc(bob, 'users/bob')))
      await assertFails(getDoc(doc(alice, 'users/bob')))
    })

    await check('create: request.resource.data is validated', async () => {
      await assertSucceeds(write(carol, 'users/carol', { name: 'Carol', role: 'member' }))
      await assertFails(write(bob, 'users/bob', { name: 'Bob', role: 'member', admin: true }))
      await assertFails(write(bob, 'users/bob', { name: 'B'.repeat(21), role: 'member' }))
      await assertFails(write(bob, 'users/bob', { name: 42, role: 'member' }))
      await assertFails(write(bob, 'users/carol', { name: 'Bob', role: 'member' }))
    })

    await check('update: compares request.resource with resource', async () => {
      await assertSucceeds(update(alice, 'users/alice', { name: 'Alicia' }))
      await assertFails(update(alice, 'users/alice', { role: 'owner' }))
    })

    await check('delete: denied by `allow delete: if false`', async () => {
      await assertFails(remove(alice, 'users/alice'))
    })

    await check('a denied write in a transaction leaves the document as it was', async () => {
      await assertFails(
        runTransaction(alice, async (tx) => {
          tx.update(doc(alice, 'users/alice'), { name: 'Al' })
          tx.set(doc(alice, 'users/bob'), { name: 'Not Bob', role: 'member' })
        }),
      )
      const snapshot = await assertSucceeds(getDoc(doc(alice, 'users/alice')))
      assert.equal(snapshot.get('name'), 'Alicia')
    })

    await check('list: a query is served when every result is allowed', async () => {
      const published = await assertSucceeds(
        getDocs(query(collection(anon, 'posts'), where('published', '==', true))),
      )
      assert.deepEqual(published.docs.map((d) => d.id), ['public'])
      const own = await assertSucceeds(getDocs(query(collection(alice, 'posts'), where('author', '==', 'alice'))))
      assert.equal(own.size, 2)
    })

    await check('list: rules are not filters — one denied result fails the query', async () => {
      await assertFails(getDocs(collection(anon, 'posts')))
      await assertFails(getDocs(collection(bob, 'posts')))
    })

    await check('create: serverTimestamp() equals request.time', async () => {
      await assertSucceeds(write(alice, 'posts/new', { author: 'alice', createdAt: serverTimestamp() }))
      await assertFails(write(alice, 'posts/old', { author: 'alice', createdAt: Timestamp.fromMillis(0) }))
      await assertFails(write(bob, 'posts/forged', { author: 'alice', createdAt: serverTimestamp() }))
    })

    await check('request.auth.token carries the custom claims of authenticatedContext', async () => {
      await assertSucceeds(getDoc(doc(root, 'admin/config/flags/beta')))
      await assertFails(getDoc(doc(alice, 'admin/config/flags/beta')))
      await assertFails(getDoc(doc(anon, 'admin/config/flags/beta')))
    })

    await check('exists() looks up another document', async () => {
      await assertSucceeds(getDoc(doc(alice, 'rooms/lobby')))
      await assertFails(getDoc(doc(bob, 'rooms/lobby')))
    })

    await check('onSnapshot: an allowed listener gets a snapshot, a denied one an error', async () => {
      const allowed = await firstEvent(doc(alice, 'users/alice'))
      assert.equal(allowed.error, undefined, String(allowed.error))
      assert.equal(allowed.snapshot.get('name'), 'Alicia')

      const denied = await firstEvent(doc(bob, 'users/alice'))
      assert.equal(denied.error?.code, 'permission-denied', String(denied.error ?? 'no error'))
    })

    // Gap, not guarantee: production evaluates request.query; fireup local
    // treats it as an error and denies. When this starts failing, move the
    // row in docs/local/README.md's "Expression support" out of "Deferred".
    await check('gap: request.query is deferred, so a rule reading it denies', async () => {
      await assertFails(getDocs(query(collection(alice, 'bounded'), limit(5))))
    })
  } finally {
    await env.cleanup()
  }

  const failed = checks.filter((c) => !c.ok)
  console.log(`\n${checks.length - failed.length}/${checks.length} checks passed`)
  // `cleanup()` deletes every app, but the SDK's gRPC channels can outlive
  // that by a keepalive interval; exit rather than wait for them.
  process.exit(failed.length === 0 ? 0 : 1)
}

main().catch((error) => {
  console.error(error)
  process.exit(1)
})
