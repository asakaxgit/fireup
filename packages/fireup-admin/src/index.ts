// A thin, opt-in helper that points Google's own `firebase-admin` at
// `fireup local`. It does two things and no more: it sets the documented
// emulator host variables every official SDK already honours, and it calls
// `initializeApp` with a project id. Every Firestore and Auth call after that is
// `firebase-admin`'s own code — nothing here reimplements or wraps an Admin API.
//
// The variables are the public contract from Google's "Connect your app to the
// emulator" pages; Fireup serves all three surfaces on one port.

import { initializeApp } from 'firebase-admin/app';
import type { App } from 'firebase-admin/app';

/** Where `fireup local` listens unless told otherwise (`--port`). */
export const DEFAULT_FIREUP_HOST = '127.0.0.1:4589';

/** The Docker Compose service's default `--project-id`. */
export const DEFAULT_FIREUP_PROJECT_ID = 'fireup-local';

/** The emulator host variables Fireup serves, all on the same `host:port`. */
export const FIREUP_EMULATOR_ENV_VARS = [
  'FIRESTORE_EMULATOR_HOST',
  'FIREBASE_AUTH_EMULATOR_HOST',
  'DATASTORE_EMULATOR_HOST',
] as const;

export type FireupEmulatorEnvVar = (typeof FIREUP_EMULATOR_ENV_VARS)[number];

export type FireupEmulatorEnv = Record<FireupEmulatorEnvVar, string>;

export interface FireupAppOptions {
  /** `host:port` of `fireup local`, with no scheme. Defaults to `127.0.0.1:4589`. */
  host?: string;
  /** Must match the server's `--project-id`. Defaults to `fireup-local`. */
  projectId?: string;
  /** A named `firebase-admin` app. Omit to initialize the default app. */
  appName?: string;
}

// `host:port`, where host is a name, an IPv4 address or a bracketed IPv6
// address. The SDKs prepend their own scheme, so `http://…` would become
// `http://http://…` in one client and a DNS failure in another.
//
// Names are an allow-list of hostname characters, not "anything but `:/`":
// the Auth client pastes the value into a URL template, so `localhost?x:4589`,
// `localhost#x:4589` or `user@localhost:4589` would match the variables yet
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

/**
 * The emulator host variables for a Fireup server, without touching
 * `process.env`. Useful for spawning a child process or printing shell exports.
 */
export const fireupEmulatorEnv = (host: string = DEFAULT_FIREUP_HOST): FireupEmulatorEnv => {
  const value = parseHost(host);
  return {
    FIRESTORE_EMULATOR_HOST: value,
    FIREBASE_AUTH_EMULATOR_HOST: value,
    DATASTORE_EMULATOR_HOST: value,
  };
};

/**
 * Writes the emulator host variables into `env` (default `process.env`).
 *
 * Throws, and writes nothing, if any of them already names a different host: a
 * process whose Firestore goes to Fireup while its Auth still goes to Google's
 * emulator — or to production — fails in ways that look like Fireup bugs.
 */
export const applyFireupEmulatorEnv = (
  host: string = DEFAULT_FIREUP_HOST,
  env: NodeJS.ProcessEnv = process.env,
): FireupEmulatorEnv => {
  const wanted = fireupEmulatorEnv(host);
  for (const name of FIREUP_EMULATOR_ENV_VARS) {
    const current = env[name];
    if (current !== undefined && current !== '' && current !== wanted[name]) {
      throw new Error(
        `fireup-admin: ${name} is already "${current}", not "${wanted[name]}". ` +
          'Unset it or pass the same host, so every client in this process talks to one server.',
      );
    }
  }
  Object.assign(env, wanted);
  return wanted;
};

/**
 * Points this process at `fireup local` and initializes a `firebase-admin` app.
 *
 * Use the returned app with `firebase-admin`'s own `getFirestore(app)` and
 * `getAuth(app)`. No credential is passed: in emulator mode the Admin SDK skips
 * credential resolution, so no service account is needed or read.
 */
export const initializeFireupApp = (options: FireupAppOptions = {}): App => {
  const projectId = options.projectId ?? DEFAULT_FIREUP_PROJECT_ID;
  if (projectId === '') {
    throw new Error('fireup-admin: projectId must not be empty');
  }
  // Before initializeApp: the Admin SDK reads FIRESTORE_EMULATOR_HOST when it
  // builds the Firestore client, which must not happen against the cloud.
  applyFireupEmulatorEnv(options.host ?? DEFAULT_FIREUP_HOST);
  return options.appName === undefined
    ? initializeApp({ projectId })
    : initializeApp({ projectId }, options.appName);
};
