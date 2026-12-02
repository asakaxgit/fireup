# fireup-admin

An optional, thin helper that points Google's official
[`firebase-admin`](https://github.com/firebase/firebase-admin-node) SDK at
`fireup local`. Fireup is not affiliated with Google or Firebase.

You do not need it. The [Quickstart](../../README.md#quickstart--switch-your-app-onto-fireup)
path — export the emulator host variables, then use `firebase-admin` or
`@google-cloud/firestore` unchanged — stays the documented way in. This package
exists for apps that would rather make that switch in code, in one call, and
have it refuse a half-switched process.

## What it does

`initializeFireupApp()`:

1. Sets `FIRESTORE_EMULATOR_HOST`, `FIREBASE_AUTH_EMULATOR_HOST` and
   `DATASTORE_EMULATOR_HOST` to one Fireup `host:port` (default
   `127.0.0.1:4589`). These are the public variables Google documents for its
   emulators; Fireup serves all three on one port.
2. Calls `firebase-admin`'s `initializeApp({ projectId })` (default
   `fireup-local`, the Docker Compose `--project-id`).

That's all it does. It does not wrap, proxy or reimplement any Admin API, and it
passes no credential. You call `getFirestore(app)` and `getAuth(app)` from
`firebase-admin` yourself.

It throws before initializing anything if one of those variables already names
a different host. A process whose Firestore goes to Fireup while its Auth
still goes to `localhost:9099` (or to production) fails in ways that look like
Fireup bugs.

```ts
import { getAuth } from 'firebase-admin/auth';
import { getFirestore } from 'firebase-admin/firestore';
import { initializeFireupApp } from 'fireup-admin';

const app = initializeFireupApp({ projectId: 'fireup-local' }); // host defaults to 127.0.0.1:4589
const db = getFirestore(app);
await db.doc('demo/hello').set({ ok: true });

const user = await getAuth(app).createUser({ email: 'dev@example.com' });
```

| Export | Does |
|---|---|
| `initializeFireupApp({ host?, projectId?, appName? })` | Sets the variables, then `initializeApp`. Returns the `App`. |
| `applyFireupEmulatorEnv(host?, env?)` | Only sets the variables (default `process.env`), with the same conflict check. |
| `fireupEmulatorEnv(host?)` | Returns the variables without setting them, e.g. for a child process's `env`. |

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
