// A thin, opt-in helper that points Google's own `firebase-admin` at
// `fireup local`. It initializes an app with a project id and hands back
// `firebase-admin`'s own Firestore and Auth for it, aimed at Fireup. Every call
// after that is `firebase-admin`'s own code — nothing here reimplements or wraps
// an Admin API.
//
// Firestore is aimed by rewriting the client's endpoint through its public
// `settings({ host, ssl })`, the call Google's "Connect your app to the Cloud
// Firestore emulator" page documents next to the environment variable. That is
// per client: nothing process-wide changes, and another app in the same process
// can still talk to Google.
//
// Auth has no such option. `firebase-admin` decides between Google and an
// emulator from `FIREBASE_AUTH_EMULATOR_HOST` alone, and the same switch makes it
// mint and accept the emulator's unsigned tokens, so `auth()` sets that variable
// — and only when it is called.

import { initializeApp } from 'firebase-admin/app';
import type { App } from 'firebase-admin/app';
import { getAuth } from 'firebase-admin/auth';
import type { Auth } from 'firebase-admin/auth';
import { getFirestore } from 'firebase-admin/firestore';
import type { Firestore } from 'firebase-admin/firestore';

/** Where `fireup local` listens unless told otherwise (`--port`). */
export const DEFAULT_FIREUP_HOST = '127.0.0.1:4589';

/** The Docker Compose service's default `--project-id`. */
export const DEFAULT_FIREUP_PROJECT_ID = 'fireup-local';

/** The Firestore database `getFirestore(app)` opens when given no id. */
const DEFAULT_DATABASE_ID = '(default)';

export interface FireupAppOptions {
  /** `host:port` of `fireup local`, with no scheme. Defaults to `127.0.0.1:4589`. */
  host?: string;
  /** Must match the server's `--project-id`. Defaults to `fireup-local`. */
  projectId?: string;
  /** A named `firebase-admin` app. Omit to initialize the default app. */
  appName?: string;
}

export interface FireupApp {
  /** The `firebase-admin` app, as `initializeApp` returned it. */
  readonly app: App;
  /** The Fireup `host:port` its clients are aimed at. */
  readonly host: string;
  /**
   * `firebase-admin`'s `getFirestore(app, databaseId)`, its endpoint rewritten
   * to `host` over plain-text gRPC. Call this before the first `getFirestore`
   * use of that database: a Firestore client's endpoint is fixed once used.
   */
  readonly firestore: (databaseId?: string) => Firestore;
  /**
   * `firebase-admin`'s `getAuth(app)`, after setting
   * `FIREBASE_AUTH_EMULATOR_HOST` to `host`. Unlike `firestore()` this is
   * process-wide: it aims every Admin Auth client in the process at Fireup.
   */
  readonly auth: () => Auth;
}

// `host:port`, where host is a name, an IPv4 address or a bracketed IPv6
// address. The SDKs prepend their own scheme, so `http://…` would become
// `http://http://…` in one client and a DNS failure in another.
//
// Names are an allow-list of hostname characters, not "anything but `:/`":
// the Auth client pastes the value into a URL template, so `localhost?x:4589`,
// `localhost#x:4589` or `user@localhost:4589` would pass a looser check yet
// send requests to port 80 or another host.
const HOST_PORT = /^(?:\[[0-9A-Fa-f:.]+\]|[A-Za-z0-9._-]+):(\d{1,5})$/;

const parseHost = (host: string): string => {
  const match = HOST_PORT.exec(host);
  const port = match === null ? 0 : Number(match[1]);
  if (port < 1 || port > 65535) {
    throw new Error(
      `fireup-admin: host must be "host:port" with no scheme, like "${DEFAULT_FIREUP_HOST}"; got "${host}"`,
    );
  }
  return host;
};

// An emulator variable aimed elsewhere beats anything this package does: the
// Firestore client lets FIRESTORE_EMULATOR_HOST override `settings({ host })`,
// and Auth has only its variable. Either way the client would quietly talk to
// another server, which fails in ways that look like Fireup bugs.
const refuseConflictingEnv = (name: string, host: string, env: NodeJS.ProcessEnv): void => {
  const current = env[name];
  if (current !== undefined && current !== '' && current !== host) {
    throw new Error(
      `fireup-admin: ${name} is "${current}", which would override "${host}". ` +
        'Unset it, or pass the same host.',
    );
  }
};

/**
 * Initializes a `firebase-admin` app for `fireup local` and returns it with
 * Firestore and Auth accessors aimed at that server.
 *
 * Nothing is aimed anywhere until `firestore()` or `auth()` is called. No
 * credential is passed: an endpoint-rewritten Firestore client and an Auth
 * client in emulator mode never resolve one, so no service account is needed
 * or read.
 */
export const initializeFireupApp = (options: FireupAppOptions = {}): FireupApp => {
  const host = parseHost(options.host ?? DEFAULT_FIREUP_HOST);
  const projectId = options.projectId ?? DEFAULT_FIREUP_PROJECT_ID;
  if (projectId === '') {
    throw new Error('fireup-admin: projectId must not be empty');
  }
  const app =
    options.appName === undefined
      ? initializeApp({ projectId })
      : initializeApp({ projectId }, options.appName);

  // `getFirestore` caches one client per database, and `settings()` may only
  // be called on it once, so remember which ones are already aimed.
  const aimed = new Map<string, Firestore>();

  const firestore = (databaseId: string = DEFAULT_DATABASE_ID): Firestore => {
    const known = aimed.get(databaseId);
    if (known !== undefined) {
      return known;
    }
    refuseConflictingEnv('FIRESTORE_EMULATOR_HOST', host, process.env);
    const db = getFirestore(app, databaseId);
    // `ssl: false` also makes the client send the emulator's
    // `Authorization: Bearer owner` header instead of asking for credentials.
    db.settings({ host, ssl: false });
    aimed.set(databaseId, db);
    return db;
  };

  const auth = (): Auth => {
    refuseConflictingEnv('FIREBASE_AUTH_EMULATOR_HOST', host, process.env);
    process.env.FIREBASE_AUTH_EMULATOR_HOST = host;
    return getAuth(app);
  };

  return { app, host, firestore, auth };
};
