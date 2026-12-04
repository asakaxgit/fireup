# fireup-admin

An optional, thin helper that points Google's official
[`firebase-admin`](https://github.com/firebase/firebase-admin-node) SDK at
`fireup local`. Fireup is not affiliated with Google or Firebase.

You do not need it. The [Quickstart](../../README.md#quickstart--switch-your-app-onto-fireup)
path — export the emulator host variables, then use `firebase-admin` or
`@google-cloud/firestore` unchanged — stays the documented way in. This package
exists for apps that would rather aim their clients in code, per app, without
exporting anything.

## What it does

`initializeFireupApp()` calls `firebase-admin`'s `initializeApp({ projectId })`
(default `fireup-local`, the Docker Compose `--project-id`) and returns that app
with two accessors aimed at one Fireup `host:port` (default `127.0.0.1:4589`):

- **`firestore(databaseId?)`** is `firebase-admin`'s own `getFirestore(app)`,
  with its endpoint rewritten through the client's public
  `settings({ host, ssl: false })`. No environment variable is set, so only this
  app's client goes to Fireup; another app in the same process can still talk to
  Google.
- **`auth()`** is `firebase-admin`'s own `getAuth(app)`, after setting
  `FIREBASE_AUTH_EMULATOR_HOST`. Admin Auth has no endpoint option: that
  variable is its only switch, and the same switch makes it mint and accept the
  emulator's unsigned tokens. So this one is process-wide, and it is only set
  when you call `auth()`.

That's all it does. It does not wrap, proxy or reimplement any Admin API, and it
passes no credential: neither client asks for one once aimed at Fireup.

Each accessor throws, and aims nothing, if `FIRESTORE_EMULATOR_HOST` or
`FIREBASE_AUTH_EMULATOR_HOST` already names a different host. The Firestore
client lets that variable win over `settings({ host })`, so the rewrite would
silently not apply, and a process whose Firestore goes to Fireup while its Auth
still goes to `localhost:9099` (or to production) fails in ways that look like
Fireup bugs.

```ts
import { initializeFireupApp } from 'fireup-admin';

const fireup = initializeFireupApp({ projectId: 'fireup-local' }); // host defaults to 127.0.0.1:4589
const db = fireup.firestore();
await db.doc('demo/hello').set({ ok: true });

const user = await fireup.auth().createUser({ email: 'dev@example.com' });
```

Call `fireup.firestore()` before the first use of that database through
`getFirestore(fireup.app)`: a Firestore client's endpoint is fixed once it has
been used, and the client throws if you try to change it later. After that,
`getFirestore(fireup.app)` returns the same aimed client.

| `initializeFireupApp({ host?, projectId?, appName? })` returns | |
|---|---|
| `app` | The `firebase-admin` `App`. |
| `host` | The Fireup `host:port`. |
| `firestore(databaseId?)` | `getFirestore(app, databaseId)`, endpoint set to `host`. |
| `auth()` | `getAuth(app)`, with `FIREBASE_AUTH_EMULATOR_HOST` set to `host`. |

`host` is `host:port` with no scheme (`localhost:4589`, `[::1]:4589`). A
scheme or a missing port throws. The SDKs add their own scheme.

## Where it lives, and why

It is in this repository, under `packages/fireup-admin`, rather than in a
separate repository. The package only means anything against the emulator
contract that `fireup local` serves, so it is versioned and tested with that
server: CI's `fireup-admin` job builds the server, starts it and drives
`firebase-admin` through this wrapper (`scripts/smoke-local-admin-wrapper.sh`).

It is **not published to npm yet** (`"private": true`). Publishing it is a
separate decision. Until then, pack it from a checkout and install the tarball:

```bash
(cd /path/to/fireup/packages/fireup-admin && npm ci && npm pack --pack-destination /tmp)
npm install /tmp/fireup-admin-0.1.0.tgz
```

Use the tarball, not `npm install /path/to/packages/fireup-admin`. A folder
install is a symlink, so the wrapper loads the `firebase-admin` in *its own*
`node_modules` instead of your app's. Your app then sees no apps:
`getFirestore()` with no argument throws "The default Firebase app does not
exist". `firebase-admin` `^13` is a peer dependency, and a tarball install
resolves it to your app's copy.

## Developing

```bash
npm ci
npm test                                   # typecheck + unit tests, no server
../../scripts/smoke-local-admin-wrapper.sh # end to end against fireup local
```
