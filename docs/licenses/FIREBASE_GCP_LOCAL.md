# Fireup — Firebase / GCP local & API license ledger

> First-party Fireup code is licensed under **Apache-2.0** (see root `LICENSE`). The Fireup name, mark and visual identity are carved out — see [`TRADEMARKS.md`](../../TRADEMARKS.md); the asset masters themselves are no longer in this repository (#114). Dependency-tree audit: [`CARGO_LICENSE_AUDIT.md`](CARGO_LICENSE_AUDIT.md).

**Status:** current as of #181 — adds `@firebase/rules-unit-testing` 6.0.0 and `firebase` 13.5.1 as test-only npm clients in `tests/local-smoke-rules/`; no new proto and no new surface. Prior: #159 — adds the optional `fireup-admin` wrapper (`packages/fireup-admin`): `firebase-admin` becomes a **peer** dependency of a first-party package, not only a test client; no new proto and no new Google artefact. Prior: #157 — persists `fireup::monitoring` audit entries to an append-only JSON Lines file (`--audit-log`); no new Google/Firebase artefact, proto, or dependency. Prior: #155 — raises `FIREUP_COVERAGE_MIN` 75→76 (README badge, `coverage.yml`, `scripts/coverage.sh`); no new Google/Firebase artefact, proto, or dependency. Prior: #154 — unit tests for hot compatibility refusal edges: Datastore helpers + entry-point refusals (GQL / explain / find_nearest / unbounded kindless / point-in-time), Firestore out-of-scope RPCs, Listen `build_target` invalid shapes, and importer encode/array/epoch edges; no new Google/Firebase artefact, proto, or dependency. Prior: #153 — re-enables `.github/workflows/integration_tests.yml` on pull requests, commits mock LevelDB fixture markers under `examples/backup_files/`, and makes silent skips fail under CI. Prior: #152 — smoke free-port picking (`scripts/lib/pick-free-port.sh`) so parallel fidelity-gate runs cannot cross-talk. Prior: #151 Postgres pushdown CI; #150 — Datastore `RunAggregationQuery` (`count`/`sum`/`avg`) from the vendored `aggregation_result.proto` / `AggregationQuery` and Google's public aggregation-queries page; GQL aggregations and nested aggregation property paths stay `UNIMPLEMENTED`. Prior: #149 named namespaces; #148 kindless ancestor; #145 projection / keys-only / `distinct_on`. No new Google/Firebase artefact, proto, or dependency. Prior: recorded fidelity oracle implementation — recorder/replay under `tests/recorded-oracle/`, offline CI replay wired into the fidelity gate; reuses the already-rowed official client SDKs (no new Google artefact). Prior: #139 — board approved a production-recorded fidelity oracle under constraints and amended `.cursor/rules/firebase-gcp-compliance.mdc` (no new Google/Firebase artefact in that PR). Prior: #114 — `brand/` and `site/` moved out to the private `saks-industries/fireup-cloud`, and the trademark carve-out that lived in `brand/LICENSE` is now root [`TRADEMARKS.md`](../../TRADEMARKS.md); no Google/Firebase artefact, proto, dependency or npm package changed. Prior: PR #81 — the gRPC stack moved from `tonic` 0.11 / `prost` 0.12 to `tonic` 0.13 / `prost` 0.13, which replaces the old HTTP/2 transport chain (`axum` 0.6 → `hyper` 0.14 → `h2` 0.3.27) with `axum` 0.8 → `hyper` 1.12 → `h2` 0.4.20 and so clears `RUSTSEC-2026-0258`; the accepted-vulnerability entry was deleted from `deny.toml` in the same change, leaving `[advisories] ignore` empty. These are version bumps inside the existing transitive gRPC transport, not new third-party components, and every replacement crate is MIT and/or Apache-2.0 — machine-checked by `cargo deny --locked check ... licenses` (`licenses ok`) against the permissive-only allow list, not asserted by hand. No Google/Firebase proto or generated stub changed; the same two service protos are compiled, by a newer `tonic-build`. Prior: PR #80 — the comparison's emulator column replaced with **measured** conformance results (the first entry covering the *running* of third-party software). Prior: PR #77 — `deny.toml` turns the permissive-only dependency policy into a CI gate instead of a periodic manual audit, and records the one accepted vulnerability (`RUSTSEC-2026-0258` in `h2`, via the pinned `tonic` 0.11); see [`CARGO_LICENSE_AUDIT.md#how-this-is-enforced`](CARGO_LICENSE_AUDIT.md#how-this-is-enforced); PR #75 — `Cargo.lock` committed and `--locked` restored in CI, which turns every "see `Cargo.toml`" pin in this ledger from a semver range into one exact version per commit; PR #72 README badges, coverage, and the comparison document (the first entry covering claims about third-party software); PR #70 Datastore `property_mask` on a mutation (masked entity writes, paired with the PR #63 property transforms); Phase 2.1 (#67) Firestore `Listen` / realtime listeners; PR #60 managed-export fidelity regression fixtures; PR #61 Phase L.1 out-of-band email flows (no mail transport); PR #58 Firestore field transforms; PR #56 first-party Apache-2.0 + brand trademark carve-out with the dependency audit recorded; PR #54 seeding restores Datastore value types; Phase 4 (#53) glue docs and the end-to-end demo; Phase 3 (#52) Datastore and Phase L (#48) Auth
**Rule:** `.cursor/rules/firebase-gcp-compliance.mdc` (always apply)

Independent implementation over **public** Google API contracts. Not affiliated with Google. Do not reverse-engineer proprietary Firebase/Google emulator binaries.

Update this ledger on every PR that adds Google/Firebase-related dependencies, protos, or generated stubs.

## Entries

### Vendored protos (`proto/google/`)

All of these come from the public [googleapis/googleapis](https://github.com/googleapis/googleapis)
repository, Apache-2.0, pinned to commit
[`57aa4dbc`](https://github.com/googleapis/googleapis/tree/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d)
and fetched by `scripts/vendor-googleapis-protos.sh`. Copyright headers are
intact — the script copies the files byte-for-byte and never edits them.

These are Google's **published API definitions**. They are not emulator source,
and nothing here was obtained by decompiling or analysing a binary.

| Proto path | Version / pin | SPDX | Upstream | How we use it | Attribution OK? | Decision |
|---|---|---|---|---|---|---|
| `google/firestore/v1/firestore.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/firestore/v1/firestore.proto) | prost/tonic codegen → `fireup local` service + test client | Yes (header intact) | Public Apache-2.0 googleapis pin |
| `google/firestore/v1/document.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/firestore/v1/document.proto) | Document/Value wire types | Yes | Same pin |
| `google/firestore/v1/common.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/firestore/v1/common.proto) | `DocumentMask`, `Precondition`, `TransactionOptions` | Yes | Same pin |
| `google/firestore/v1/write.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/firestore/v1/write.proto) | `Write`/`WriteResult` for `Commit` | Yes | Same pin |
| `google/firestore/v1/query.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/firestore/v1/query.proto) | `StructuredQuery` types — filters, ordering, projection — now served by `RunQuery` | Yes | Same pin |
| `google/firestore/v1/aggregation_result.proto`, `bloom_filter.proto`, `explain_stats.proto`, `pipeline.proto`, `query_profile.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [dir](https://github.com/googleapis/googleapis/tree/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/firestore/v1) | Transitive imports of `firestore.proto`; compiled, not served | Yes | Same pin — pulled automatically by the import closure |
| `google/api/annotations.proto`, `client.proto`, `field_behavior.proto`, `http.proto`, `launch_stage.proto`, `routing.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [dir](https://github.com/googleapis/googleapis/tree/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/api) | Service annotations required to compile the Firestore service | Yes | Same pin |
| `google/rpc/status.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/rpc/status.proto) | Error status in batch write responses | Yes | Same pin |
| `google/type/latlng.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/type/latlng.proto) | `geoPointValue`; also used by the Datastore export parser | Yes | Re-pinned to the same commit as the Firestore protos (previously an unpinned copy) |
| `google/datastore/v1/datastore.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/datastore/v1/datastore.proto) | prost/tonic codegen → `fireup local` Datastore service + test client | Yes (header intact) | Public Apache-2.0 googleapis pin (Phase 3) |
| `google/datastore/v1/entity.proto`, `query.proto`, `aggregation_result.proto`, `query_profile.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [dir](https://github.com/googleapis/googleapis/tree/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/datastore/v1) | Entity/Key/Value/Query types for Datastore service + migrator Entity decode | Yes | Debt cleared — now on the same pin as Firestore via `scripts/vendor-googleapis-protos.sh` |
| `google/datastore/admin/v1/datastore_admin.proto`, `index.proto`, `migration.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [dir](https://github.com/googleapis/googleapis/tree/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/datastore/admin/v1) | Message stubs for admin surface (compiled; not served in Phase 3) | Yes | Same pin; replaces the unpinned `admin.proto` stub |
| `google/longrunning/operations.proto` | googleapis @ `57aa4dbc` | Apache-2.0 | [link](https://github.com/googleapis/googleapis/blob/57aa4dbce5d23b2115b2732b10dcb7ddc8e8698d/google/longrunning/operations.proto) | Transitive import of Datastore Admin | Yes | Same pin |

### Rust dependencies added for `fireup local`

| Dependency | Version / pin | SPDX | Upstream | How we use it | Attribution OK? | Decision |
|---|---|---|---|---|---|---|
| `tonic` | 0.11 | MIT | [crates.io](https://crates.io/crates/tonic) | gRPC server + generated client | Yes (crate license) | Public OSS, not Google code. Pinned to the 0.11 line because it tracks `prost` 0.12, which the export parser already uses — one prost version in the tree. |
| `tonic-build` | 0.11 | MIT | [crates.io](https://crates.io/crates/tonic-build) | build-time service codegen from the public protos | Yes | Same line as `tonic` |
| `tokio-stream` | 0.1 (`net`) | MIT | [crates.io](https://crates.io/crates/tokio-stream) | `ReceiverStream` for handing multiplexed connections to tonic and for server streaming | Yes | Public OSS |
| `async-trait` | 0.1 | MIT OR Apache-2.0 | [crates.io](https://crates.io/crates/async-trait) | async methods on the `Store` trait (`src/local/store.rs`) | Yes (crate license) | Public OSS. Added in Phase 1 as a **direct** dependency; it was already in the tree via `tonic`, so no new third-party code enters the build. |
| `@google-cloud/firestore` (npm, **test- and demo-only**) | ^7.11.0 | Apache-2.0 | [npm](https://www.npmjs.com/package/@google-cloud/firestore) | `tests/local-smoke/` SDK smoke test and `demo/` (Phase 4); never linked or redistributed | Yes | Google's own *open-source* client library, used as a client against our server — the documented, non-RE way to verify API compatibility. Not vendored; installed on demand by `scripts/smoke-local-firestore.sh` and `scripts/demo-export-to-sql.sh`. |
| `@google-cloud/datastore` (npm, **test- and demo-only**) | ^9.2.1 | Apache-2.0 | [npm](https://www.npmjs.com/package/@google-cloud/datastore) | `tests/local-smoke-datastore/` SDK smoke test and `demo/` (Phase 4); never linked or redistributed | Yes | Same rationale as the Firestore smoke client. Installed on demand by `scripts/smoke-local-datastore.sh` and `scripts/demo-export-to-sql.sh`. |
| `base64` | 0.22 | MIT OR Apache-2.0 | [crates.io](https://crates.io/crates/base64) | base64url JWT segments and base64 password digests in `src/local/auth/` | Yes (crate license) | Public OSS, not Google code. Added in Phase L as a **direct** dependency; it was already in the tree transitively, so no new third-party code enters the build. |
| `sha2` | 0.11 | MIT OR Apache-2.0 | [crates.io](https://crates.io/crates/sha2) | salted SHA-256 password digests for locally stored accounts (`src/local/auth/user.rs`) | Yes (crate license) | Public OSS (RustCrypto), not Google code. Already in the tree transitively. Chosen over hand-rolling a hash; **not** a production password-storage scheme — see the Phase L notes below. |
| `firebase-admin` (npm, **test-only**) | ^13.0.0 | Apache-2.0 | [npm](https://www.npmjs.com/package/firebase-admin) · [source](https://github.com/firebase/firebase-admin-node) | `tests/local-smoke/auth-smoke.mjs` only — drives the privileged auth surface over `FIREBASE_AUTH_EMULATOR_HOST`; never linked or redistributed | Yes | Google's own *open-source* Admin SDK, used as a client against our server. Same precedent as `@google-cloud/firestore`: the documented, non-RE way to verify API compatibility, and explicitly permitted by `.cursor/rules/firebase-gcp-compliance.mdc`. Not vendored; installed on demand by `scripts/smoke-local-auth.sh`. |
| `firebase` (npm, **test-only**) | ^11.0.0 | Apache-2.0 | [npm](https://www.npmjs.com/package/firebase) · [source](https://github.com/firebase/firebase-js-sdk) | `tests/local-smoke/auth-smoke.mjs` only — drives the end-user auth surface via `connectAuthEmulator()`; never linked or redistributed | Yes | Google's own *open-source* client JS SDK. Needed in addition to `firebase-admin` because the client and admin SDKs speak to different halves of Identity Toolkit (`/v1/accounts:*` and `/v1/token` vs `/v1/projects/{p}/accounts*`), so neither alone proves the surface works. Not vendored; installed on demand. |
| `@firebase/rules-unit-testing` (npm, **test-only**) | 6.0.0, exact; locked in `tests/local-smoke-rules/package-lock.json` | Apache-2.0 | [npm](https://www.npmjs.com/package/@firebase/rules-unit-testing) · [source](https://github.com/firebase/firebase-js-sdk/tree/main/packages/rules-unit-testing) | `tests/local-smoke-rules/smoke.mjs` only — loads rules and drives the Firestore surface as signed-in, signed-out and rules-disabled callers; never linked or redistributed | Yes | Google's own *open-source* rules testing library, used as a client against our server — the documented, non-RE way to verify that the library's workflow works. Not vendored; installed by `scripts/smoke-local-rules.sh` and by CI's `npm ci`. See the #181 notes. |
| `firebase` (npm, **test-only**, rules smoke) | 13.5.1, exact; locked in `tests/local-smoke-rules/package-lock.json` | Apache-2.0 | [npm](https://www.npmjs.com/package/firebase) · [source](https://github.com/firebase/firebase-js-sdk) | `tests/local-smoke-rules/smoke.mjs` only — the peer `@firebase/rules-unit-testing` 6 requires (`^13.0.0`), and the modular Firestore API the checks call; never linked or redistributed | Yes | Same open-source client JS SDK as the auth-smoke row above, on the major line the rules library requires. Pinned exactly so a library update is a reviewed change, not a CI surprise. |
| `firebase-admin` (npm, **peer dependency** of `packages/fireup-admin`) | ^13.0.0 (peer); ^13.0.0 dev, exact version in `packages/fireup-admin/package-lock.json` | Apache-2.0 | [npm](https://www.npmjs.com/package/firebase-admin) · [source](https://github.com/firebase/firebase-admin-node) | `packages/fireup-admin` imports `initializeApp`, `getFirestore`, `getAuth` and their types from it; the app that installs the wrapper supplies its own copy. Never vendored, bundled or redistributed: `files` ships only first-party `dist/` | Yes | Same open-source Admin SDK as the test-only row above, now also a peer of a first-party package. The wrapper calls the SDK's public `initializeApp`, aims Firestore through the public `settings({ host, ssl })` and Auth through the documented `FIREBASE_AUTH_EMULATOR_HOST`; it reimplements no Admin API. See the #159 notes. |

### Phase 1 notes (#47)

No new Google or Firebase artefact was introduced. The durable store is built on
dependencies the migrator already used (`tokio-postgres`, `deadpool-postgres`),
and `async-trait` above is the only new direct dependency.

The JSONB payload format in `src/local/value_json.rs` follows the **published**
JSON encoding of `google.firestore.v1.Value` as documented in the public
Firestore REST reference and the vendored `document.proto`. It was written from
those public definitions; no emulator storage format was inspected or
reverse-engineered, and the choice of layout (one row per document, key columns
split out, seconds+nanos timestamps) is Fireup's own.

The HTTP `/` and `/health` routes are Fireup's own surface, not a reimplementation
of any Google endpoint. Their payloads are first-party.

### Phase 2 notes (#49)

No new Google or Firebase artefact, no new proto, and no new Rust dependency.
The proto pin is unchanged at googleapis `57aa4dbc`; `query.proto` and
`write.proto` were already vendored and compiled, and Phase 2 only starts
serving the RPCs that use them.

The query semantics in `src/local/query.rs` — the value sort order, the
treatment of a document that lacks a filtered or ordered field, `NaN` handling,
and the implicit `__name__` tiebreak — were written from the **public** Firestore
query documentation and the vendored `query.proto`. No emulator was run,
decompiled, or observed to derive them, and no Google test suite or fixture was
used. Where our behaviour is known to differ from production Firestore, the
difference is published in the fidelity matrix in `docs/local/README.md` rather
than left for a user to discover.

The transaction model in `src/local/transactions.rs` (opaque 16-byte tokens, a
60-second lifetime matching the documented limit, and optimistic
concurrency via the read set) is Fireup's own design against the public
three-RPC contract. Google's transaction implementation was not inspected.

`@google-cloud/firestore` stays test-only and un-vendored. The Phase 2 smoke
test drives more of it (queries, `listDocuments()`, `listCollections()`,
`runTransaction()`, `bulkWriter()`), still purely as a **client** against our
server, which is the documented and non-reverse-engineering way to check API
compatibility.

### Phase L — Firebase Auth / Identity Platform (#48)

**No new Google or Firebase artefact was introduced.** No proto was added: the
Identity Toolkit surface is REST/JSON, so there is nothing to generate stubs
from. The two new direct dependencies (`base64`, `sha2`, both rowed above) are
public Rust crates already present transitively.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| Public Identity Toolkit / Firebase Auth REST reference | Published Google documentation | Endpoint paths, request and response field names, `kind` discriminators, and the error codes clients match on (`EMAIL_EXISTS`, `INVALID_PASSWORD`, `EMAIL_NOT_FOUND`, `WEAK_PASSWORD`, `TOKEN_EXPIRED`, …) |
| Public Firebase ID-token reference | Published Google documentation | The ID token claim set: `iss`, `aud`, `sub`, `user_id`, `auth_time`, `iat`, `exp`, `email`, `email_verified`, `firebase.identities`, `firebase.sign_in_provider`, custom claims at the top level |
| `FIREBASE_AUTH_EMULATOR_HOST` | Documented emulator environment variable (explicitly allowed by the project rule) | The convention that the API host becomes the first path segment, so SDKs reach `/identitytoolkit.googleapis.com/v1/...` and `/securetoken.googleapis.com/v1/token` |
| Behaviour of Google's **open-source** client SDKs (`firebase-js-sdk`, `firebase-admin-node`, Apache-2.0) | Open source, public repositories | Confirmation that in emulator mode those clients accept a JWT with `"alg": "none"` and an empty signature, verifying claims without a signature |
| Publicly documented emulator REST control endpoints | Published Google documentation | `DELETE /emulator/v1/projects/{p}/accounts` (clear accounts) and `GET /emulator/v1/projects/{p}/config` |

**No reverse engineering.** The Firebase Emulator Suite was not decompiled,
disassembled, or binary-analysed, and no proprietary emulator source, asset, or
data file was copied or consulted. Where behaviour is not publicly documented it
is **not implemented**: phone auth, multi-factor enrolment and the rest of the
Identity Platform `v2` surface, and federated providers all answer `501` with a
message naming the gap. (Out-of-band email flows were in that list until
PR #61; see the Phase L.1 notes below.) Reading Google's own
Apache-2.0-licensed *client* libraries to learn what a client expects is use of
open source, not reverse engineering of a closed binary.

#### Unsigned tokens, and why there is no key material

Production ID tokens are signed with a Google private key. Fireup has no such
key, and generating or shipping one would mean producing **production-shaped key
material**, an explicit non-goal of this phase. So `src/local/auth/token.rs`
mints unsigned JWTs (`alg: none`, empty signature) — the shape the open-source
SDKs accept in emulator mode. Nothing in the repository is, or generates, a
signing key, certificate, or API key.

Consequence, stated in the code, the CLI `--help`, the startup log, and
`docs/local/README.md`: anything that can reach the port can obtain a session
for any account. `fireup local` binds loopback by default.

#### First-party, not a reimplementation of anything Google ships

- The **refresh-token format** is Fireup's own base64url JSON envelope. Clients
  treat a refresh token as opaque by contract, so there was no wire format to
  match. Revocation is expressed through the documented `validSince` /
  `tokensValidAfterTime` semantics.
- The **account storage layout** (`fireup_local_auth_users`, its partial unique
  email index, epoch-millisecond `bigint` timestamps) is Fireup's own choice. No
  emulator storage format was inspected.
- **Password hashing** is a per-account salt and a single SHA-256 pass. This is
  deliberately *not* a production scheme — it has no work factor. It exists so a
  shared local database does not hold plaintext passwords. The `passwordHash`
  and `salt` fields in admin lookup responses are our own values in the
  documented field names; they are not compatible with, and must not be imported
  into, a real Identity Platform project.
- The `removedAccounts` count in the clear-accounts response is a first-party
  addition to an otherwise empty documented response body.

#### No claim of affiliation

Neither the code, the CLI help, the discovery document, nor the documentation
claims to be the Firebase Emulator Suite or to be affiliated with Google. The
discovery document at `GET /` carries the independent-implementation notice, and
`identitytoolkit.googleapis.com` appears only as the name of the *public API
contract being implemented*.

### Phase L.1 — out-of-band email flows (#61)

**No new Google or Firebase artefact was introduced**, and no new dependency of
any kind: this is `src/local/auth/oob.rs` plus handlers, a table, and tests. The
previous Phase L note listed out-of-band email flows among the gaps that answer
`501`; they are now served, and that sentence is superseded by this section.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| Public Identity Toolkit REST reference for `accounts:sendOobCode`, `accounts:resetPassword`, `accounts:update`, `accounts:signInWithEmailLink` | Published Google documentation | Endpoint paths, the `requestType` enum values (`PASSWORD_RESET`, `VERIFY_EMAIL`, `EMAIL_SIGNIN`, `VERIFY_AND_CHANGE_EMAIL`), the `kind` discriminators, and the error codes clients match on (`INVALID_OOB_CODE`, `EXPIRED_OOB_CODE`, `MISSING_OOB_CODE`, `INVALID_REQ_TYPE`, `EMAIL_NOT_FOUND`, …) |
| Public "email action link" / custom-email-handler documentation | Published Google documentation | The link's query parameters and their names: `mode`, `oobCode`, `apiKey`, `continueUrl`, `lang`, and the `mode` values `resetPassword`, `verifyEmail`, `signIn`, `verifyAndChangeEmail` |
| Public Auth emulator documentation | Published Google documentation | That the local convention for "no mail transport" is a REST endpoint listing the pending codes — `GET /emulator/v1/projects/{p}/oobCodes` — rather than an SMTP client |
| Behaviour of Google's **open-source** client SDK (`firebase-js-sdk`, Apache-2.0) | Open source, public repository | That its `ActionCodeURL` link parser asserts on `apiKey`, `oobCode` and a known `mode` together and yields nothing without all three. Found by running the SDK against this server, then confirmed in its published source. This is why the link carries an `apiKey` even though nothing here validates one. |
| Admin SDK `generate*Link` request shapes (`firebase-admin-node`, Apache-2.0) | Open source, public repository | That those methods POST to `/v1/projects/{p}/accounts:sendOobCode` with `returnOobLink: true` and address the account by `email` rather than by session |

**No reverse engineering.** Nothing was decompiled, disassembled, or
binary-analysed, and no proprietary emulator source, asset, data file, or
rendered page was copied or consulted. Reading Google's own Apache-2.0 *client*
libraries to learn what a client requires is use of open source.

#### First-party, not a reimplementation of anything Google ships

- **The landing page is not a copy of anyone's.** Production links land on a
  Google-hosted page. Fireup serves `GET /emulator/action`, its own route under
  the local-only `/emulator/` namespace, answering **JSON** that names the
  pending action and the call that completes it. It exists so a generated link
  resolves to something instead of a 404, and its response carries a notice
  saying it is not a Google page and not part of the Identity Toolkit API. No
  Google page's markup, copy, or styling was reproduced.
- **The code format is Fireup's own**: 32 random bytes as base64url. An
  `oobCode` is opaque to clients by contract — they hand it back verbatim — so
  there was no wire format to match, exactly as with refresh tokens.
- **The one-hour lifetime is Fireup's choice**, applied uniformly to all four
  request types. It is the published default for a password reset link; a single
  number for every type is one fewer thing to be surprised by locally, and the
  shortest documented default is the conservative pick. It is not a claim about
  what any other implementation does.
- **The code storage layout** (`fireup_local_auth_oob_codes`, its own table with
  no foreign key to the accounts table, epoch-millisecond `bigint` timestamps)
  is Fireup's own choice. No emulator storage format was inspected.
- **The `apiKey` placeholder** in a link requested without one is the sentence
  `fireup-local-does-not-check-api-keys`, deliberately not key-shaped: the
  parameter is required by the official client parser, and nothing here
  validates it. No real or realistic API key appears anywhere in the repository.
- **First-party additions to documented responses:** `removedOobCodes` in the
  clear responses, and the `notice` / `mode` / `applied` / `finishWith` fields
  on the landing route, which is a first-party route to begin with.

#### What is still not served

Phone verification as an OOB request type (`requestType:
PHONE_VERIFICATION`) answers `501` naming phone auth as the non-goal, alongside
the rest of the Phase L gaps. Nothing sends email. Tokens remain unsigned and
labelled as such in the code, the CLI `--help`, the startup log, and
`docs/local/README.md`.

### Phase 3 — Datastore API on the shared store (#52)

**New Google artefacts:** the public `google.datastore.v1.Datastore` service
proto and its import closure, re-pinned to the same googleapis commit as
Firestore (clears the ledger debt on the previously unpinned Datastore entity /
query / admin copies). No new Rust crates. One new **test-only** npm package
(`@google-cloud/datastore`).

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| Public `google.datastore.v1` protos @ `57aa4dbc` | Apache-2.0 googleapis | Service RPCs, Entity/Key/Value/Mutation/Query wire types |
| Public Cloud Datastore API reference | Published Google documentation | Lookup/RunQuery/Commit/BeginTransaction/AllocateIds behaviour |
| `DATASTORE_EMULATOR_HOST` | Documented emulator environment variable (explicitly allowed) | Official Node client points at our port |
| Seed mapping already in `src/local/seed.rs` | First-party | Kind/id path elements → Firestore collection/document segments |

**No reverse engineering.** The Firebase Emulator Suite / Datastore emulator
binaries were not decompiled or consulted. Kind → collection mapping reuses the
export-seed path Fireup already owned.

#### Kind mapping and fidelity limits

- A Datastore key path `Kind/id` (and ancestors) becomes
  `projects/{p}/databases/{d}/documents/{Kind}/{id}/…` in the shared store, so
  Firestore and Datastore see the same rows.
- Datastore's empty `database_id` is normalised to Firestore's `(default)`.
- Non-default **namespaces** are refused (`UNIMPLEMENTED`), matching seed.
- Digit-only document ids round-trip as numeric Datastore ids; a string name
  that happens to be all digits is therefore indistinguishable after a store
  round-trip.
- GQL, aggregations, projection queries, cursors, property transforms, and
  nested property masks answer `UNIMPLEMENTED`.

### Phase 4 — glue docs and the end-to-end demo (#53)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`. The
phase adds documentation (`docs/local/END_TO_END.md`, README positioning) and a
demo (`scripts/demo-export-to-sql.sh`, `demo/`).

`demo/package.json` declares `@google-cloud/firestore` and
`@google-cloud/datastore` at the same version ranges the smoke tests already
use, re-scoped in the rows above. They remain Google's own Apache-2.0
**client** libraries, installed on demand, used only to drive our server, and
never vendored, linked, or redistributed. No new third-party code enters the
build; the demo is not part of the Rust build at all.

#### Positioning claims introduced in this phase

The compliance rule governs what the project may claim, so the new README
positioning is recorded here rather than left to marketing:

| Claim | Basis |
|---|---|
| "Independent implementation of public Google API contracts" | Already the standing claim; repeated verbatim in `README.md`, `docs/local/README.md`, and the `GET /` discovery document |
| "Not the Firebase Emulator Suite, not affiliated with or endorsed by Google" | Required by the rule; now stated in the top-level `README.md` too, which previously said nothing about the local data plane at all |
| "Complements floci-gcp rather than replacing it" | A statement about Fireup's own scope — deep on export fidelity and SQL, not wide on the cloud surface. No claim is made about floci-gcp's internals, licence, or behaviour, and nothing of theirs was inspected, vendored, or copied. The port choice (`4589`, beside their `4588`) is a collision-avoidance decision, documented in `docs/local/README.md`. |
| "Auth tokens are unsigned; no Google key material ships" | Phase L notes above; unchanged |

**Documentation correction made in this phase.** The previous seeding note in
`docs/local/README.md` said the export parser "erases Firestore value types …
`{"timestampValue": …}` becomes a plain JSON string". That was wrong about our
own first-party parser: it emits a *tagged map* (`__fireup_type__`, defined in
`src/types.rs`) which `fireup import` consumes to pick `bytea`/`timestamptz`/
`point`/`text`. `fireup local seed` ignored the tag, which was the actual gap.
Both that file and `src/local/seed.rs` were corrected to describe the real
behaviour. No code behaviour changed in this phase; the gap itself was closed in
PR #54 below.

### Seeding restores Datastore value types (#54)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`.

`src/local/seed.rs` now reads the first-party `__fireup_type__` tags
`src/types.rs` defines and restores `bytesValue`/`timestampValue`/
`geoPointValue`/`referenceValue`. Both the tag vocabulary and the target value
types are already ours or already vendored: the tags are Fireup's own invention
for JSON that has no native form for a Datastore blob, timestamp, geo point, or
key, and the value types come from the public `google/firestore/v1/document.proto`
already in the ledger. The restore reuses `src/local/value_json.rs`, so no new
parsing of any Google format was added.

The demo's SDK half (`demo/read-with-sdk.mjs`) now asserts the four real types
instead of asserting the gap. It still uses Google's own open-source
`@google-cloud/firestore` purely as a **client** against our server, which is the
documented, non-reverse-engineering way to verify API compatibility. No version
range changed.


### Repo licence decision (#56)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** Declares first-party Fireup code as **Apache-2.0** (root
`LICENSE` + `Cargo.toml` `license = "Apache-2.0"`), records the
`cargo license` audit in `docs/licenses/CARGO_LICENSE_AUDIT.md`, and carves
brand/trademark assets out under `brand/LICENSE`. Vendored googleapis protos
remain Apache-2.0 at the existing pin; this change only settles the previously
undeclared (and inconsistently MIT-labelled) first-party grant.

### Firestore field transforms (#58)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`;
`google/firestore/v1/write.proto`, already rowed above, is where
`DocumentTransform.FieldTransform` lives, and it has been compiled into the tree
since Phase 0 — this change serves four of its cases instead of refusing them.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| The comments on `DocumentTransform.FieldTransform` in the vendored `write.proto` | Published Apache-2.0 googleapis definition, already in this ledger | The normative semantics: `increment` setting a missing or non-numeric field to the operand, double contagion, integer overflow resolving to the largest-magnitude integer, the array transforms treating a non-array field as empty, cross-type numeric equality with `NaN == NaN` and `null == null`, the array transforms' `null` transform result, and `REQUEST_TIME` being millisecond-precision and identical across one transaction |
| Public Firestore `FieldValue` documentation | Published Google documentation | Which sentinels clients actually emit, which is why `maximum`/`minimum` are refused rather than implemented |
| Behaviour of Google's **open-source** `@google-cloud/firestore` client (Apache-2.0) | Open source, public repository | Which wire shape the SDK picks for a sentinel (a masked `update` plus `update_transforms`), verified by running it as a **client** against our server in `tests/local-smoke/smoke.mjs` |

**No reverse engineering.** The Firebase Emulator Suite was not decompiled,
disassembled, or binary-analysed, and no proprietary emulator source or data was
copied or consulted. What is not served stays an explicit `UNIMPLEMENTED` or
`INVALID_ARGUMENT`: `maximum`, `minimum`, and a transform on a nested field
path. (The Datastore spelling, `Mutation.property_transforms`, was refused when
this note was written and is served as of PR #63; PR #70 below adds the
`property_mask` it pairs with.)

### Timestamp range in the stored value encoding (#69)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`.

The years 0001–9999 bound this change enforces is **published**, not inferred
from any emulator. It is the documented range of `google.protobuf.Timestamp`
itself — `0001-01-01T00:00:00Z` to `9999-12-31T23:59:59.999999999Z`, carried
into this tree in the `prost-types` doc comment on `Timestamp`
(Apache-2.0, already rowed above) — and it matches the timestamp range in the
public Firestore data-types documentation. Nothing was inspected, run, or
reverse-engineered to find it; the previous behaviour was simply wider than the
format it writes.

**Fidelity limits this change records rather than hides.** A timestamp outside
that range now fails the write with `INVALID_ARGUMENT` in both stores instead
of being written and then failing every read. Payloads a previous build wrote
with a signed five-digit year remain readable, which is a deliberately wider
read path than write path and is documented as such in
`src/local/value_json.rs` and `docs/local/README.md`.

### Managed-export fidelity regression fixtures (#60)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`. This
change adds test fixtures and tests, plus fixes to first-party decode/import
code in `src/leveldb_parser/`, `src/schema_analyzer/` and `src/data_importer/`.

**The fixtures are generated, not obtained.**
`tests/fixtures/generate_edge_export.py` writes both `export-edge-*` trees from
scratch, the same way `generate_datastore_export.py` already writes the base
trees. **No Google test suite, sample export, or fixture was used**, and no
export was obtained from a Google service to copy. An independent reader written
from the published LevelDB log spec
(`tests/support/export_log_reader.rs`, plus `verify_datastore_export.py`) checks
them, so the fixtures stand on the spec rather than on any artefact of Google's.

#### What the generator was written from

| Source | Status | How it was used |
|---|---|---|
| `storage_onestore_v3.EntityProto` field numbering already documented in this repo — the header comment of `src/leveldb_parser/entity_proto.rs` and the table in `tests/fixtures/README.md` | First-party Fireup documentation, written in PR #42 from public sources and already covered by the `src/leveldb_parser/` row below | The legacy payload encoding this change extends: `Reference.name_space = 20` for the namespace partitions and `EntityProto.raw_property = 15` for the unindexed property |
| The vendored `google/datastore/v1/entity.proto` | Published Apache-2.0 googleapis definition, already rowed in this ledger | `PartitionId.namespace_id = 4`, for the `export-edge-v1` tree's namespaced keys |
| `leveldb/db/log_format.h` (the LevelDB log record format) | Public, BSD-licensed, already the basis of `src/leveldb_parser/` | 32 KiB blocks and the `FIRST`/`MIDDLE`/`LAST` fragmenting this change exercises for the first time |
| Public PostgreSQL documentation on identifier length (`NAMEDATALEN`) and `numeric` input (`NaN`, `Infinity`) | Public, not Google | The two fixes that depend on what the server accepts |

**No reverse engineering.** The Firebase Emulator Suite and the Cloud SDK were
not decompiled, disassembled, binary-analysed, or run to derive the managed
export layout. The directory shapes exercised here — `output-N` shards and
`namespace_<ns>/kind_<Kind>/` partitions — are from the published
`gcloud datastore export` / `gcloud firestore export` documentation.

**Fidelity limits this change records rather than hides.** A Datastore double is
mapped to PostgreSQL `numeric`, which has no negative zero, so `-0.0` survives
parsing but reads back as `0`; the fixture and test are in the tree and the gap
is recorded in #62. `maximum`/`minimum`-style gaps from prior phases are
unaffected.

### Phase 2.1 — Firestore `Listen` / realtime listeners (#67)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`:
`firestore.proto` (`ListenRequest`, `ListenResponse`, `Target`, `TargetChange`)
and `write.proto` (`DocumentChange`, `DocumentDelete`, `DocumentRemove`,
`ExistenceFilter`) were already vendored and compiled, and this phase only
starts serving the RPC that uses them. The change feed uses `tokio`'s
`broadcast`/`watch` channels, already direct dependencies.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| Vendored `google/firestore/v1/firestore.proto` and `write.proto` | Public Apache-2.0 googleapis, already rowed above | The `Listen` message shapes, the five `TargetChangeType` values, and the documented meaning of each — including that `ADD`/`CURRENT`/`RESET` must eventually reach a consistent snapshot while `NO_CHANGE`/`REMOVE` need not |
| Public Firestore API reference for `Listen` | Published Google documentation | Target identity rules, `once`, the `resume_token`/`read_time` resume contract, and the `DocumentDelete` vs `DocumentRemove` distinction |
| Behaviour of Google's **open-source** client SDK (`@google-cloud/firestore`, Apache-2.0) | Open source, public repository | Confirmation that a client delivers a snapshot on `NO_CHANGE` with empty `target_ids` and a `read_time`, which is why the server emits that whole-stream marker. Read from the public source and verified by driving the published SDK as a **client**; nothing was decompiled |

**No reverse engineering.** The Firebase Emulator Suite was not run,
decompiled, disassembled, or observed to derive any of this, and no Google test
suite or fixture was used. The design choices are Fireup's own: an in-process
`broadcast` feed, a `Store` decorator as the publish point, and per-change
re-evaluation of a query target. Where the behaviour is known to differ from
production Firestore — the in-process-only feed, the per-change rescan, no
resume tokens, no `ExistenceFilter` — the difference is published in the
fidelity matrix in `docs/local/README.md` rather than left for a user to find.

`@google-cloud/firestore` stays test-only and un-vendored. The smoke test now
drives `onSnapshot()` on a document and on a query, still purely as a **client**
against our server. No version range changed.

### PostgreSQL pushdown for equality/range query filters (#65)

No new dependency, no new proto, no new vendored code. What is new is first-party
SQL that applies a subset of a Firestore query's predicates in the database
before the rows reach the in-process engine.

**Sources.** Firestore's published query documentation and the public
"sort order of Firestore values" reference, plus the `googleapis` protos already
vendored under `proto/` and already rowed in this ledger. The value-ordering
source is named in `src/local/query.rs`, which is the one definition of those
semantics; `src/local/postgres_filter.rs` only restates a *subset* of it in SQL.
No Google emulator binary was inspected, and no query-planner behaviour was
reconstructed — there is no planner here to clone. Deciding *what* a query means
stays in Rust; the SQL only decides what to read.

**Why that boundary matters for this rule.** The translation is deliberately
sound-but-not-exact: it must return a superset of the matching rows and may
return extra ones, and `Query::evaluate` still decides every result. A predicate
the translation cannot express faithfully is not expressed at all — the row falls
through to the engine. So the pushdown cannot introduce behaviour that was not
already derived from the public contract, and it cannot quietly diverge from the
in-memory backend. `tests/local_query_pushdown_tests.rs` enforces that by running
49 query shapes through both paths and requiring identical answers.

**Gaps stated rather than hidden**, per the "undocumented behaviours deferred"
item: every predicate that stays in-process (`!=`, `not-in`, the array
operators, `==` on arrays and maps, bytes ranges, ranges on null/geo/array/map,
an `OR` with one untranslatable branch, limit/offset/cursors, and the whole
Datastore query surface) is tabulated with its reason in `docs/local/README.md`
and in the module docs. The index added to the schema is a GIN index on the
existing `fields` column; no index is implied to the client, and the "no indexes
and no index errors" limit in the fidelity matrix is unchanged — production
Firestore still rejects queries this serves.

**Defect found, not fixed:** `value_json` cannot decode its own encoding of a
timestamp outside years 0001–9999. Recorded in #69 rather than silently
narrowed or worked around.
### Datastore `property_mask` on a mutation (#70)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** The proto pin is unchanged at googleapis `57aa4dbc`;
`google/datastore/v1/datastore.proto`, already rowed above, is where
`Mutation.property_mask` and `PropertyMask` live, and both have been compiled
into the tree since Phase 3 (#52) — this change serves the field instead of
refusing it, completing the pairing PR #63 started.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| The comments on `Mutation.property_mask` and `PropertyMask` in the vendored `datastore.proto` | Published Apache-2.0 googleapis definition, already in this ledger | Every rule the implementation encodes, quoted in the code and in `docs/local/README.md`: only masked properties are updated and others are left untouched; "properties referenced in the mask but not in the entity are deleted"; "none of the properties in the mask may have a reserved name, except for `__key__`"; "this field is ignored for `delete`"; "a path must not be empty"; dots separate nested property names and `.`/`\` in a name must be escaped; and — from `property_transforms` on the same message — that the transforms apply "regardless of the property mask … after the operation" |
| The vendored `google/firestore/v1/write.proto` (`Write.update_mask`) | Published Apache-2.0 googleapis definition, already rowed above | The equivalent Firestore rule, which is why both surfaces now share one masked-write primitive in `src/local/store.rs` rather than two readings of the same sentence |
| Behaviour of Google's **open-source** `@google-cloud/datastore` client (Apache-2.0) | Open source, public repository | Confirmation that a masked write round-trips as the official library encodes it, verified by running it as a **client** against our server in `tests/local-smoke-datastore/smoke.mjs`. As in PR #63, `propertyMask` has no handwritten surface, so the mask is sent through the generated `DatastoreClient` the same package exports and read back through the handwritten `datastore.get()` |

**No reverse engineering.** The Firebase Emulator Suite and the Cloud Datastore
emulator were not decompiled, disassembled, binary-analysed, or run to derive
this behaviour, and no proprietary emulator source or data was copied or
consulted. Nothing was inferred from observing a Google service: every rule
above is a sentence in the published proto.

**Fidelity limits this change records rather than hides.** A nested mask path
(`foo.bar`) and an escaped property name stay `UNIMPLEMENTED` on both surfaces —
a nested mask has to merge *into* a stored map, and overwriting the whole parent
property would be worse than refusing. An empty path and a reserved name other
than `__key__` are `INVALID_ARGUMENT`. `docs/local/README.md` carries the full
table, every row of it is probed by the PR #64 conformance suite against the
official SDKs, and this change closes the previously recorded "no field deletion
through a mask" limit rather than leaving it half-true — the row PR #64 had
pinned as a `documented-divergence` is now a served row with a probe that
asserts the deletion.

### README badges, coverage, and the comparison document (#72)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** This change adds CI workflows, a coverage script, README
badges, and `docs/local/COMPARISON.md`. It is the first change in this
repository whose deliverable is a **statement about other people's software**,
so the sourcing rules matter more than usual, not less.

#### Scope: Google's products only, by decision

The comparison was first drafted with a fourth column for a third-party
local-cloud emulator. **The CEO's call on PR #72 was to omit it for now**, so
the document compares Fireup against Google's Firebase Emulator Suite, Google's
`gcloud` Datastore emulator, and the production service — all three of them the
thing Fireup is an independent implementation *of*, and all three documented by
the same vendor whose API contracts we implement. That keeps this ledger's
subject matter where it has always been.

The document says in prose that other third-party emulators exist and are not
compared yet, without naming or characterising any of them. Re-adding a
competitor column is gated on running a conformance suite against it rather than
reading its README (#80), and on a fresh publication decision.

#### What the comparison was written from

| Source | Status | How it was used |
|---|---|---|
| `docs/local/README.md` and `tests/conformance/matrix.json` | First-party | The entire Fireup column. It is not re-typed: `cargo test --test fidelity_matrix_tests` compares every comparison row whose label matches a matrix row, so the two cannot diverge |
| [Firebase Emulator Suite docs](https://firebase.google.com/docs/emulator-suite), [Firestore emulator](https://firebase.google.com/docs/emulator-suite/connect_firestore), [Auth emulator](https://firebase.google.com/docs/emulator-suite/connect_auth), [Datastore emulator](https://cloud.google.com/datastore/docs/tools/datastore-emulator) | Public Google documentation | The emulator columns, including short verbatim quotations of documented limitations |
| [Firestore documentation](https://firebase.google.com/docs/firestore) | Public Google documentation | The production column |

**No reverse engineering, and no running of anything.** The Firebase Emulator
Suite was not decompiled, disassembled, binary-analysed, or executed to produce
the comparison. Nothing was observed on the wire. The comparison document says
this about itself, per column, and labels every unverified cell `not documented`
rather than guessing — so a reader can tell which cells are evidence (ours,
probed in CI) and which are a reading of Google's documentation.

**No code or text copied.** Quotations are short factual statements of
documented limitations, each attributed inline and linked in the document's
Sources table. No Google documentation prose was reproduced beyond those
quotations.

**Trademarks are used nominatively.** "Firebase", "Firestore", "Datastore" and
"Google Cloud" appear to identify the products being compared. The comparison
restates the independent-implementation position and links this ledger; the
top-level README's notice is unchanged.

**Claims about Google's emulator are deliberately conservative.** Where it
serves something Fireup refuses — aggregations, streaming `Write`, Security
Rules, Functions triggers — the document says so plainly, in a table and again
in prose, and recommends Google's emulator for those cases. Where Google's docs
do not say, the cell reads `not documented`, never a guess.

#### Tooling

| Tool | Version / pin | SPDX | Upstream | How we use it | Attribution OK? | Decision |
|---|---|---|---|---|---|---|
| `cargo-llvm-cov` | installed in CI, not pinned in `Cargo.toml` | Apache-2.0 OR MIT | crates.io | Measures line coverage in `scripts/coverage.sh`; never linked into the binary | Yes (crate licence) | Developer/CI tool only; not a dependency of the shipped artefact |
| shields.io badge images | n/a — hotlinked URLs | n/a | shields.io | Three static badges in `README.md` (coverage floor, fidelity-matrix count, licence) | n/a | Images rendered by a third party at read time; no code or asset vendored |

### `Cargo.lock` committed, so this ledger becomes checkable (#75)

**No new dependency of any kind, and no dependency moved.** `Cargo.lock` was in
`.gitignore`; this change tracks it and restores `--locked` to CI. The lock file
records the 229-crate resolution the repository was already building and testing
against — `cargo metadata --locked` agrees with `Cargo.toml`, so not one version
changed.

**Why it matters here and not only in CI.** Several rows in this ledger record
their pin as "see `Cargo.toml`", which is a semver *range*, not a version. A
reader auditing whether `prost` 0.12.x was the Apache-2.0 release we claim could
not tell which 0.12.x any given build used, and two builds of the same commit
could legitimately differ. With the lock file tracked, every row's "version /
pin" resolves to one exact version per commit, and `--locked` makes CI fail
rather than silently re-resolve. The rule asks for a record that is "auditable
after the PR is merged"; this is the mechanism that makes it so.

| Artefact | Version / pin | SPDX | Upstream | How we use it | Attribution OK? | Decision |
|---|---|---|---|---|---|---|
| `Cargo.lock` | first-party, generated | Apache-2.0 (repo) | Fireup | Pins the exact resolved version of all 229 transitive crates per commit | N/A | First-party generated metadata. Every entry resolves to `registry+https://github.com/rust-lang/crates.io-index`; checked for git dependencies, local path dependencies, and credentials — none present |
| `cargo-deny` | 0.20.2, installed locally, not in CI | Apache-2.0 OR MIT | crates.io | Audited the committed lock file once, for this change; never linked into the binary | Yes (crate licence) | Developer tool. Adding it to CI is [#77](https://github.com/asakaxgit/fireup/pull/77), not this change — see below |

#### The one known advisory, now fixed rather than carried

`cargo deny check` against the committed lock file reports `advisories ok,
bans ok, licenses ok, sources ok`. Nothing is accepted; `[advisories] ignore` in
`deny.toml` is empty.

It reported one vulnerability when this section was written:
**`RUSTSEC-2026-0258`** in `h2` 0.3.27 (empty `DATA` frames queued without
limit; unbounded memory or a length-overflow panic; low severity), reached as
`fireup → tonic 0.11 → axum 0.6 → hyper 0.14 → h2 0.3`. The fix needed
`h2 >= 0.4.16`, hence hyper 1.x, hence **tonic 0.12+** — and `Cargo.toml` pinned
tonic 0.11 deliberately, so the local data plane and the export parser would
share one `prost` version. That made it a migration rather than a lock-file bump,
so [#77](https://github.com/asakaxgit/fireup/pull/77) recorded the acceptance with a review date and
[#81](https://github.com/asakaxgit/fireup/pull/81) did the migration: tonic 0.13 / prost 0.13, which
makes the chain `fireup → tonic 0.13 → axum 0.8 → hyper 1.12 → h2 0.4.20`, still
on a single `prost`. The `ignore` entry went with it, which
`-D advisory-not-detected` in the CI job required rather than merely encouraged.

`cargo-audit` is not installed in this workspace and overlaps
`cargo deny check advisories`, so only one of the two is worth adopting.
### Measuring the comparison instead of reading it (#80)

**No new Google or Firebase artefact enters the repository, no new proto, no new
Rust dependency, and no new npm package.** The proto pin is unchanged at
googleapis `57aa4dbc`. What this change adds is a **method**: Google's published
emulator was *executed locally* and its public API was asked questions.
PR #72's note above says the Firebase Emulator Suite was not "decompiled,
disassembled, binary-analysed, or executed" to produce the comparison. The last
word of that list is superseded here. The first three remain true, and they are
the line that was not crossed.

#### The method

Black-box conformance testing of a **published** API contract, driven by the
vendor's own Apache-2.0 client libraries — the same method PR #45 established
for verifying Fireup itself, pointed the other way. The official
`@google-cloud/firestore` and `@google-cloud/datastore` libraries already rowed
in this ledger honour the documented `FIRESTORE_EMULATOR_HOST` /
`DATASTORE_EMULATOR_HOST` variables, so a conformance probe reaches any server
implementing the same contract. `tests/conformance/node/observe.mjs` runs the
existing probes and records what came back (`serves` / `refuses` / `diverges` /
`error` / `timeout` / `not-measurable`) instead of asserting Fireup's claimed
status; `scripts/conformance-target.sh` points it at a host.

**No reverse engineering.** Nothing was decompiled, disassembled, or
binary-analysed. No JAR, class file, native image, or container layer was
unpacked or inspected. No code, configuration, test, fixture, or asset was
copied out of the emulator, and nothing from it was vendored here — the
artefacts in `docs/local/measurements/` are first-party output of our own probes
(a row id, a verdict, and the target's own error string). Running a published
binary and writing down what its public API answers is observation; taking it
apart is not, and was not done.

#### What was run

| Target | Artefact | Licence | How it was obtained and run | Measured |
|---|---|---|---|---|
| Firebase Emulator Suite | `cloud-firestore-emulator` **v1.22.0**, downloaded by `firebase-tools` 15.35.0 | Firebase CLI Apache-2.0; the emulator JAR is **closed-source** | `firebase emulators:start --only firestore,auth --project demo-fireup-local` with a Temurin JRE 21, Firestore on `:18080` and Auth on `:19099` (the documented `8080` was occupied on the measuring host). Separately, the **same JAR** run as `java -jar … --host=127.0.0.1 --port=18081 --database-mode=datastore-mode`. `--database-mode` is the JAR's own published CLI flag — listed in its `--help`, and what `gcloud emulators firestore start --database-mode=datastore-mode` sets — which the Firebase CLI does not expose. Invoking a documented flag on a published binary is use, not analysis | 2026-11-06 |
| `fireup local` | this commit, in-memory store, `:4589` | Apache-2.0 (first-party) | The negative control. `observe.mjs` asserts nothing about *who* is answering, so without it a harness bug is indistinguishable from a target divergence | 2026-11-06 |

No request was made to a billable Google service. The "Firestore on GCP" column
of the comparison therefore stays documentation-sourced and carries no measured
cell. The `demo-` project prefix keeps the emulator from attempting to reach any
non-emulated Google service, and no credential of any kind was supplied to it.

#### Scope: still Google's products only

PR #72's decision above stands unchanged. This change measures Google's
emulator — the thing Fireup is an independent implementation *of* — and does not
add a column for, name, or characterise any third-party emulator. The
comparison's prose still says only that others exist and are not compared here.
The measurement recipe in `tests/conformance/README.md` is deliberately generic,
because the gate on publishing a named third-party comparison is a publication
decision, not a technical capability.

#### What the comparison now claims, and on what basis

`docs/local/COMPARISON.md` marks every cell `[M]` (measured) or `[D]`
(documented), names the emulator version and the date it was measured, and
commits the raw per-row output under `docs/local/measurements/`. What this
changes, in both directions:

| Claim | Direction | Basis |
|---|---|---|
| The Firebase Emulator Suite **does** emulate Datastore; all 20 `not emulated` cells were wrong | Against our previous document | Measured: the JAR answers every Datastore RPC with `INVALID_ARGUMENT: Database mode not set to Datastore Mode`, and serves 20/20 measurable Datastore rows under `--database-mode=datastore-mode`, including GQL, aggregations, every property transform, and every `property_mask` row |
| It **refuses** `PartitionQuery`, with the same gRPC status Fireup uses | In Fireup's favour | Measured: `UNIMPLEMENTED: Method google.firestore.v1.Firestore/PartitionQuery is unimplemented` |
| PR #70's `property_mask` reading of `datastore.proto` was correct | In Fireup's favour | Measured: Fireup and the reference implementation agree on all six measurable mask rows |
| Four bugs in **Fireup** | Against us | Measured against the reference implementation; stated in the comparison with the emulator's verbatim error, and filed as follow-up issues |

The four Fireup bugs are worth naming here, because two of them are claims this
project published about itself and got wrong: `fireup local` accepts an
`order_by` with a term after `__name__` and serves a descending `__name__` scan,
both of which the emulator and production reject — and the second has a
conformance probe *asserting* the divergent behaviour. A probe stops a row
changing silently; it cannot stop a row from having been wrong when it was
written. On the auth surface, `accounts:batchCreate` answered `405` with a
self-contradictory message and `projects:createSessionCookie` answered
`404 PROJECT_NOT_FOUND` from mis-parsing the `{project}:customMethod` colon, so
two rows the matrix correctly calls `UNIMPLEMENTED` refused in a shape that did
not name the gap. PR #82 fixed both; the replacement refusals were
re-measured against `main` at `5d015dc` on 2026-11-06 rather than transcribed
from the fix, and both now answer `501 OPERATION_NOT_ALLOWED` naming the
missing capability.

**Trademarks are used nominatively**, as before: "Firebase", "Firestore",
"Datastore" and "Google Cloud" appear only to identify the products being
compared. The independent-implementation notice at the top of `COMPARISON.md` is
preserved and extended to describe the measurement method and the line it does
not cross.

#### Tooling used to run the target

Neither is a dependency of anything this project ships; both were fetched into a
scratch directory outside the repository and neither is vendored.

| Tool | Version | SPDX | Upstream | How we use it | Decision |
|---|---|---|---|---|---|
| Eclipse Temurin JRE/JDK | 21.0.13+9 | GPL-2.0-with-classpath-exception | [adoptium.net](https://adoptium.net/) | The JRE Google's emulator documents as a prerequisite ("a Java JRE version 21 or greater") | Public OSS runtime, run outside the repository; nothing links against it |
| `firebase-tools` | 15.35.0 | MIT | [npm](https://www.npmjs.com/package/firebase-tools) | Downloads and starts Google's emulator. The JAR it fetches is closed-source and was **run, never inspected** | Google's own published CLI, used as published |

### Brand assets moved to a private repo (#114)

**No new Google or Firebase artefact, no new proto, no new Rust dependency, and
no new npm package.** Nothing about the vendored googleapis pin, the compiled
stubs, or the first-party Apache-2.0 grant changes; the dependency tree is
untouched and `cargo deny ... licenses` sees the same graph.

What changes is where the trademark carve-out is *stated*. Fireup now ships as
an open core plus a private commercial repo: `brand/` and `site/` were deleted
from this repository and imported, with their history, into the private
`saks-industries/fireup-cloud`. The carve-out text that lived in `brand/LICENSE`
from PR #56 is now [`TRADEMARKS.md`](../../TRADEMARKS.md) at the repository
root, and `NOTICE`, `README.md` and
[`CARGO_LICENSE_AUDIT.md`](CARGO_LICENSE_AUDIT.md) point there instead.

The PR #56 entry above is left as written: it describes what PR #56 did, and
`brand/LICENSE` was the right path on that day.

Two things this deliberately does **not** do. It does not narrow the terms —
`TRADEMARKS.md` carries PR #56's text forward and adds an explicit list of what
needs no permission (describing compatibility, attributing a fork), which
PR #56 left implicit. And it does not rewrite this repository's history: the
assets stay recoverable from it, because what protects the mark is the carve-out
plus Apache-2.0 §6, not secrecy. A force-push would break every clone and fork
and buy nothing a licence does not already give us.

Nominative use of Google's marks is unaffected and restated in
`TRADEMARKS.md`: "Firebase", "Firestore", "Datastore" and "Google Cloud" name
the products whose public contracts Fireup implements, and Fireup remains an
independent implementation with no Google affiliation.

## Existing Fireup notes (pre-local-cloud)

| Dependency | Version / pin | SPDX | Upstream | How we use it | Attribution OK? | Decision |
|---|---|---|---|---|---|---|
| `prost` / `prost-types` / `prost-build` | see `Cargo.toml` | Apache-2.0 | crates.io | Protobuf decode/codegen for export EntityProto / Datastore entities | Yes (crate license) | Public OSS; not Google proprietary emulator code |
| Vendored / hand-written wire decoding in `src/leveldb_parser/` | first-party | Apache-2.0 (repo) | Fireup | Managed export parsing | N/A | First-party; based on public LevelDB / documented export formats — not RE of Firebase Emulator Suite |


### Recorded fidelity oracle policy

Board decision: approve recording fidelity verdicts against a production Firebase/GCP sandbox, with constraints. The recorder, verdict fixtures, and offline CI replay land under `tests/recorded-oracle/` and `scripts/recorded-oracle-*.sh`; see `docs/local/RECORDED_ORACLE.md`.

| Constraint | Rule |
|---|---|
| Doc citation | Record only scenarios whose expected behaviour a public Google doc already states; link that doc next to each case (`catalog.json`) |
| Divergence | A recorded divergence with no doc behind it, or production disagreeing with the doc, becomes "mark unsupported", never "copy production" |
| Oracle source | Never use Google's Firebase Emulator Suite as an oracle (`record.mjs` refuses emulator host env vars) |
| Credentials | Throwaway Spark-plan sandbox projects; credentials as Paperclip secrets only; never committed, logged, written to fixtures, or given to CI |
| Cadence | Record on demand or on a schedule only, never per PR; CI replays offline via `scripts/recorded-oracle-replay.sh` inside the fidelity gate |
| Budget | $0 cash — no billing account attached (Firestore cannot be spend-capped on Blaze) |
| Fixtures | Store pass/fail verdicts on the cited assertion only — never raw responses, tokens, or timings |

#### Recorded oracle sources and deps

| Artefact | Version / pin | SPDX | Upstream | How we use it | Attribution OK? | Decision |
|---|---|---|---|---|---|---|
| `@google-cloud/firestore` (npm, **test-only**, recorded-oracle) | ^7.11.0 | Apache-2.0 | [npm](https://www.npmjs.com/package/@google-cloud/firestore) | `tests/recorded-oracle/` record + offline replay scenarios | Yes | Same open-source client already rowed for `tests/local-smoke/`; reused, not vendored |
| `@google-cloud/datastore` (npm, **test-only**, recorded-oracle) | ^9.2.1 | Apache-2.0 | [npm](https://www.npmjs.com/package/@google-cloud/datastore) | Datastore-mode oracle scenarios | Yes | Same as the Datastore smoke client row |
| `firebase` / `firebase-admin` (npm, **test-only**, recorded-oracle) | ^11 / ^13 | Apache-2.0 | npm | Declared for Auth surface parity with local-smoke; Auth cases use the public Identity Toolkit REST paths directly | Yes | Already used by `tests/local-smoke/auth-smoke.mjs` |
| [Firestore add data](https://firebase.google.com/docs/firestore/manage-data/add-data) | public docs | n/a | Google | Citation for `firestore.create-then-get` | n/a | Public doc only |
| [Firestore get data](https://firebase.google.com/docs/firestore/query-data/get-data) | public docs | n/a | Google | Citation for `firestore.get-missing` | n/a | Public doc only |
| [Datastore entities](https://cloud.google.com/datastore/docs/concepts/entities) | public docs | n/a | Google | Citation for `datastore.insert-then-lookup` | n/a | Public doc only |
| [Identity Toolkit REST — signInWithPassword](https://firebase.google.com/docs/reference/rest/auth#section-sign-in-email-password) | public docs | n/a | Google | Citations for Auth sign-in cases | n/a | Public REST reference; no proprietary emulator |
| [Firestore export and import](https://firebase.google.com/docs/firestore/manage-data/export-import) | public docs | n/a | Google | Capture steps and prerequisites (billing, bucket, IAM roles) in `docs/local/LIVE_EXPORT_VALIDATION.md` | n/a | Public doc only. `tests/recorded-oracle/live-export-seed.mjs` reuses the `@google-cloud/firestore` row above; `gcloud` is an operator tool, not a dependency |
| [Export and import data in the Emulator Suite](https://firebase.google.com/docs/emulator-suite/install_and_configure#export_and_import_emulator_data) | public docs | n/a | Google | The interim check in `docs/local/LIVE_EXPORT_VALIDATION.md`: `firebase emulators:export` writes the export that `scripts/live-export-validate.sh` reads | n/a | Public doc only. Run with `firebase-tools` 15.38.1 (Apache-2.0, an operator tool installed outside the tree), which downloaded the closed-source `cloud-firestore-emulator` v1.22.0 JAR, on a Temurin JDK 21, under a `demo-` project with no credentials. Same method as #80: the emulator is executed and its published output consumed. It is not decompiled, disassembled or inspected, and no part of it, and no export it writes, is committed. `tests/recorded-oracle/live-export-diff.mjs` reads documents back through the `@google-cloud/firestore` row above (`getAll`, i.e. `BatchGetDocuments`) and shells out to `psql`. No new dependency |

Sandbox project ids (`fireup-oracle-firestore`, `fireup-oracle-datastore`) are Spark-plan only; credentials never enter this repository.

### #143 — inequality `orderBy` normalisation

No new dependency, proto, or artefact. `src/local/query.rs` now applies the
**public** [StructuredQuery `orderBy` normalisation](https://firebase.google.com/docs/firestore/reference/rest/v1/StructuredQuery)
(append unordered inequality fields lexicographically, then `__name__`, in the
last explicit term's direction) to the compiled sort order and therefore to
cursors — previously the same rule was only used to refuse
`.where(…).orderBy('__name__')`. Checked with the already-rowed open-source
`@google-cloud/firestore` client via the new
`semantics.inequality-appends-to-order` matrix/probe row. No emulator binary
was decompiled or unpacked.

| Checklist item | #143 |
|---|---|
| No RE of proprietary binaries | Yes — public StructuredQuery REST reference + open-source client as a client |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC / already-vendored `query.proto`); the REST StructuredQuery `orderBy` prose is the named public source above |
| Undocumented behaviours deferred / listed unsupported | Yes — no new undocumented behaviour claimed; Enterprise-edition unstable ordering is out of scope |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | n/a — nothing added |

### #144 — duplicate non-key `order_by`

No new dependency, proto, or artefact. `Query::compile` refuses a repeated
non-key field in the wire `order_by` with
`INVALID_ARGUMENT: order by clause cannot contain duplicate fields <field>`,
matching the production refusal shape already used for the neighbouring
key-terminal rule (#85). The public StructuredQuery REST page does not name
the duplicate rule in prose; the refusal is the same class of
local-pass/production-fail parity as #85, gated by
`semantics.no-duplicate-order-fields`. Checked with the already-rowed
open-source client / raw gRPC over the vendored public protos. No emulator
binary was decompiled or unpacked.

| Checklist item | #144 |
|---|---|
| No RE of proprietary binaries | Yes — vendored public protos + open-source client as a client; no binary inspected |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC); neighbours the #85 / #143 order rules |
| Undocumented behaviours deferred / listed unsupported | Yes — only the explicit-wire duplicate case is refused; inequality-appended terms do not double an explicit field |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | n/a — nothing added |

### #145 — Datastore projection / keys-only / `distinct_on`

No new dependency, proto, or artefact. `RunQuery` serves `Query.projection`
(including keys-only `__key__`), `distinct_on` / SDK `groupBy`, and sets
`EntityResult.ResultType` to `KEY_ONLY` or `PROJECTION` from the vendored
`query.proto` and Google's public
[projection queries](https://cloud.google.com/datastore/docs/concepts/queries#projection_queries)
page. Nested (dotted) projection / `distinct_on` paths stay `UNIMPLEMENTED`.
Entities missing a projected property are absent. Checked with the
already-rowed `@google-cloud/datastore` client. No emulator binary was
decompiled or unpacked.

| Checklist item | #145 |
|---|---|
| No RE of proprietary binaries | Yes — public docs + vendored protos + open-source client as a client |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC); the public projection queries page is named above |
| Undocumented behaviours deferred / listed unsupported | Yes — nested projection paths refused; kindless / GQL / aggregations unchanged |
| Independent-implementation blurb preserved where relevant | Yes — unchanged on `src/local/datastore.rs` |
| No production key material | n/a — nothing added |

### #159 — Optional `fireup-admin` wrapper around `firebase-admin`

A first-party TypeScript package at `packages/fireup-admin` (Apache-2.0, like
the rest of the repository, and `"private": true`, so not published).
`initializeFireupApp()` calls `firebase-admin`'s public
`initializeApp({ projectId })`. Its `firestore()` rewrites the Firestore
client's endpoint with the public `settings({ host, ssl: false })`, which
Google's "Connect your app to the Cloud Firestore emulator" page documents
alongside the environment variable; no variable is set. Its `auth()` sets
`FIREBASE_AUTH_EMULATOR_HOST`, the variable Google's "Connect your app to the
Authentication emulator" page documents, because Admin Auth has no endpoint
option. Each refuses to aim anything if the matching variable already names
another host. It passes no credential and reimplements no Admin API. Every
Firestore and Auth call is the unmodified SDK's.

- **`firebase-admin`**: rowed above as a peer dependency. It was already in the
  tree as a test client.
- **`typescript`** (Apache-2.0) and **`@types/node`** (MIT): dev-only build
  tools for the package. Neither is Google- or Firebase-related, and neither is
  shipped.
- **No new proto, no new REST or gRPC surface.** The server is unchanged.

`scripts/smoke-local-admin-wrapper.sh` and CI's `fireup-admin` job build the
server, start it, and drive `firebase-admin` through the wrapper. The job
round-trips a Firestore document and creates, reads and deletes an Auth user.

| Checklist item | #159 |
|---|---|
| No RE of proprietary binaries | Yes — the SDK's public `initializeApp` and Firestore `settings()`, and the public Auth emulator variable, only |
| New deps/protos logged in this ledger | Yes — `firebase-admin` re-scoped as a peer; dev tools named above; no protos |
| For a REST/JSON surface: public sources named | n/a — no new surface |
| Undocumented behaviours deferred / listed unsupported | n/a — no API behaviour change |
| Independent-implementation blurb preserved where relevant | Yes — the package README and `package.json` description state that Fireup is not affiliated with Google or Firebase |
| No production key material | Yes — no credential passed or shipped |

### #155 — Raise unit coverage floor to 76%

No new dependency, proto, or artefact. Locks the supporting line-coverage
gate one point higher after measured main coverage of **77.76%** on #154
([Coverage run 46098097992](https://github.com/asakaxgit/fireup/actions/runs/46098097992)).
Updates `FIREUP_COVERAGE_MIN` in `coverage.yml` / `scripts/coverage.sh`, the
README badge and CI table, and `PROJECT_STATUS.md`. An 80% floor is deferred
until there is more headroom.

| Checklist item | #155 |
|---|---|
| No RE of proprietary binaries | Yes — CI floor / docs only |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a — no new surface |
| Undocumented behaviours deferred / listed unsupported | n/a — no API behaviour change |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | n/a — nothing added |

### #154 — Hot compatibility module unit tests

No new dependency, proto, or artefact. Adds `#[cfg(test)]` coverage for
published-contract refusal / fidelity edges on the hot modules named in the
coverage plan:

- `src/local/datastore.rs` — helper refusals (kindless property filters,
  `compile_projection` / `distinct_on`, aggregation aliases, cursor decode,
  `NOT_IN`+`IN`) plus Datastore entry-point refusals (GQL, `explain_options`,
  `find_nearest`, unbounded kindless, point-in-time reads / `read_time`
  transactions, multi-kind queries)
- `src/local/firestore.rs` — out-of-scope RPCs answer `UNIMPLEMENTED` without
  opening a stream; point-in-time `ListCollectionIds` refused
- `src/local/watch.rs` — Listen `build_target` invalid shapes (empty documents
  target, missing target type, query without `structured_query`)
- `src/data_importer/importer.rs` — encode/array escaping and millisecond
  epoch timestamp fidelity for Postgres parameters

No behaviour change outside tests. `FIREUP_COVERAGE_MIN` is unchanged.

| Checklist item | #154 |
|---|---|
| No RE of proprietary binaries | Yes — tests only; paths already grounded in public docs + vendored protos |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC / local importer); neighbours #145 / #150 / Listen matrix |
| Undocumented behaviours deferred / listed unsupported | Yes — nested projection / aggregation paths and out-of-scope RPCs stay `UNIMPLEMENTED` |
| Independent-implementation blurb preserved where relevant | Yes — unchanged on datastore / firestore / watch modules |
| No production key material | n/a — nothing added |

### #152 — Smoke scripts pick free ports (parallel gate safety)

No new dependency, proto, or artefact. When no port argument is given,
`smoke-local-{firestore,auth,datastore}.sh`, `conformance-local.sh`, and
`recorded-oracle-replay.sh` bind loopback port 0 via Node and use the
kernel-assigned port (`scripts/lib/pick-free-port.sh`). An explicit port
keeps the previous behaviour. Guarded by
`workflow_yaml_tests::smoke_scripts_pick_a_free_port_when_none_is_given`.

| Checklist item | #152 |
|---|---|
| No RE of proprietary binaries | Yes — first-party shell helper only |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a — no new surface |
| Undocumented behaviours deferred / listed unsupported | n/a — no API behaviour change |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | n/a — nothing added |

### #151 — Postgres pushdown suites in auto CI

No new dependency, proto, or artefact. CI wiring only: the
`postgres-store` job in `.github/workflows/ci.yml` runs the differential
pushdown suites and the durable store tests with `FIREUP_TEST_POSTGRES_URL`,
and `tests/postgres_test_env.rs` refuses a silent skip under `CI` /
`GITHUB_ACTIONS`.

| Checklist item | #151 |
|---|---|
| No RE of proprietary binaries | Yes — no binaries touched; CI wiring and first-party test guard only |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a — no new surface |
| Undocumented behaviours deferred / listed unsupported | n/a — no behaviour change |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | Yes — CI uses a disposable service-container password, not production credentials |
| Recorded-oracle cases cite a public doc; no raw production responses, tokens, or credentials committed | n/a — no oracle cases |

### #150 — Datastore RunAggregationQuery (count / sum / avg)

No new dependency, proto, or artefact — `aggregation_result.proto` and
`AggregationQuery` were already vendored. `RunAggregationQuery` serves
`count()` / `sum()` / `avg()` over a nested structured `Query` from Google's
public
[aggregation queries](https://cloud.google.com/datastore/docs/aggregation-queries)
page. GQL aggregations and nested aggregation property paths stay
`UNIMPLEMENTED`. Checked with the already-rowed `@google-cloud/datastore`
client. No emulator binary was decompiled or unpacked.

| Checklist item | #150 |
|---|---|
| No RE of proprietary binaries | Yes — public docs + vendored protos + open-source client as a client |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC); the public aggregation-queries page is named above |
| Undocumented behaviours deferred / listed unsupported | Yes — GQL aggregations / nested aggregation paths / Firestore aggregations unchanged |
| Independent-implementation blurb preserved where relevant | Yes — unchanged on `src/local/datastore.rs` |
| No production key material | n/a — nothing added |

### #149 — Datastore named namespaces

No new dependency, proto, or artefact. Non-empty `PartitionId.namespace_id`
maps onto a Fireup-private `__ns__/{namespace_id}/` prefix under the documents
root so default-namespace document names stay byte-identical. Queries take the
request partition's namespace; reserved `__.*__` namespace ids are
`INVALID_ARGUMENT`. Implemented from the vendored `entity.proto` `PartitionId`
and Google's public
[multitenancy](https://cloud.google.com/datastore/docs/concepts/multitenancy)
page. Checked with the already-rowed `@google-cloud/datastore` client. No
emulator binary was decompiled or unpacked.

| Checklist item | #149 |
|---|---|
| No RE of proprietary binaries | Yes — public docs + vendored protos + open-source client as a client |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC); the public multitenancy page is named above |
| Undocumented behaviours deferred / listed unsupported | Yes — GQL / aggregations unchanged; seed/export still skip namespaces |
| Independent-implementation blurb preserved where relevant | Yes — unchanged on `src/local/datastore.rs` |
| No production key material | n/a — nothing added |

### #148 — Kindless ancestor queries

No new dependency, proto, or artefact. Ancestor-bounded kindless `RunQuery`
(no kind + `HAS_ANCESTOR`) returns the ancestor and every descendant of any
kind, from Google's public
[kindless queries](https://cloud.google.com/datastore/docs/concepts/queries#kindless_queries)
page. Property-value filters and non-`__key__` orders on a kindless query are
`INVALID_ARGUMENT`. Fully unbounded kindless stays `UNIMPLEMENTED`. Checked
with the already-rowed `@google-cloud/datastore` client. No emulator binary was
decompiled or unpacked.

| Checklist item | #148 |
|---|---|
| No RE of proprietary binaries | Yes — public docs + vendored protos + open-source client as a client |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a (gRPC); the public kindless queries page is named above |
| Undocumented behaviours deferred / listed unsupported | Yes — unbounded kindless / GQL / aggregations / namespaces unchanged |
| Independent-implementation blurb preserved where relevant | Yes — unchanged on `src/local/datastore.rs` |
| No production key material | n/a — nothing added |

### #173 — `fireup shadow` against production Firestore

`fireup shadow` forwards SDK calls to a primary backend and compares its
answers with Fireup's. The primary can be production Firestore
(`https://firestore.googleapis.com`), called as an ordinary client over its
public gRPC API with the already-vendored `firestore.proto` stubs. The proxy
uses a token the user's own command prints (for example
`gcloud auth print-access-token`). Fireup ships no credential and stores none.
The token is sent to the primary only, never to the shadow, and is not written
to the report.

The TLS stack this needs (tonic's `tls-ring` and `tls-native-roots` features:
`rustls`, `ring`, `rustls-native-certs`) is general-purpose open-source code,
not Google code. Its licences are recorded in
`docs/licenses/CARGO_LICENSE_AUDIT.md`, which adds `ISC` for `ring`,
`rustls-webpki` and `untrusted`.

| Checklist item | #173 |
|---|---|
| No RE of proprietary binaries | Yes — production is called as a client over its public API; nothing inspected |
| New deps/protos logged in this ledger | Yes — no Google dependency or proto added; the non-Google TLS crates are noted above and in the cargo licence audit |
| For a REST/JSON surface: public sources named | n/a (gRPC, vendored protos) |
| Undocumented behaviours deferred / listed unsupported | Yes — `Listen`/`Write` unshadowed and HTTP/1.1 not relayed to a TLS primary, stated in `docs/local/SHADOW.md` |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | Yes — tokens come from the user's command at run time; none committed, and none given to CI |

### #178 — Firestore Security Rules control plane

`fireup local` can be given a Cloud Firestore Security Rules file, with
`--rules-file` or with `PUT /emulator/v1/projects/{p}:securityRules`, and reads
the caller of each gRPC request into a `RequestAuth`. The rules are stored, not
evaluated: no request is decided by them yet. No dependency, proto, or npm
package is added to the repository.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| [`@firebase/rules-unit-testing`](https://github.com/firebase/firebase-js-sdk/tree/main/packages/rules-unit-testing) 6.0.0, `loadFirestoreRules` | Open source (Apache-2.0), public repository | The control request: `PUT /emulator/v1/projects/{projectId}:securityRules` with body `{"rules":{"files":[{"content":...}]}}`, and that the client checks only for a success status and reports the response text otherwise. Read from the package's published source, then confirmed by running that client against this server; installed in a scratch directory, not added to the repository |
| [Test your Cloud Firestore Security Rules](https://firebase.google.com/docs/firestore/security/test-rules-emulator) and [Build unit tests](https://firebase.google.com/docs/rules/unit-tests) | Published Google documentation | That a local Firestore with no rules loaded serves every request, and that rules are loaded per project from a test suite |
| [Get started with Cloud Firestore Security Rules](https://firebase.google.com/docs/firestore/security/get-started) | Published Google documentation | That server client libraries bypass Security Rules — why `Bearer owner` is read as a privileged caller |
| Google's open-source server client libraries (`@google-cloud/firestore`, `firebase-admin-node`, Apache-2.0) | Open source, public repositories | That they send `authorization: Bearer owner` to an endpoint named by `FIRESTORE_EMULATOR_HOST`. Already relied on by the measured auth rows (#80) |
| [Firebase ID token claims](https://firebase.google.com/docs/auth/admin/verify-id-tokens) and [`request.auth`](https://firebase.google.com/docs/rules/rules-and-auth) | Published Google documentation | `request.auth.uid` from `sub`, and the claim set — custom claims included — as `request.auth.token` |
| [Firebase Rules API `Ruleset.source`](https://firebase.google.com/docs/reference/rules/rest/v1/projects.rulesets#Ruleset) | Published Google documentation | That a ruleset is a list of `files`, each with `content` and an optional `name` |

The success body, the `GET` of the same path, and the per-project keying are
Fireup's own and are labelled so in `docs/local/README.md`; they copy nothing.

| Checklist item | #178 |
|---|---|
| No RE of proprietary binaries | Yes — public docs and the open-source `@firebase/rules-unit-testing` client, run as a client; the Emulator Suite was neither run nor inspected |
| New deps/protos logged in this ledger | Yes — none added; the client used for verification ran from a scratch directory |
| For a REST/JSON surface: public sources named | Yes — rowed above |
| Undocumented behaviours deferred / listed unsupported | Yes — rules are not evaluated and not parsed, stated in `docs/local/README.md`, in every response (`"enforced": false`) and in the startup log; the success body and `GET` are labelled Fireup-local |
| Independent-implementation blurb preserved where relevant | Yes — on `src/local/rules/mod.rs` |
| No production key material | Yes — ID tokens stay unsigned; nothing signs or verifies a signature |

### #179 — Firestore Security Rules parser and path matcher

A loaded rules file is parsed into its `match` / `allow` / `function`
structure, and a file that does not parse is refused at load. The `match` tree
finds the `allow` statements that apply to a document path and method, and
each Firestore RPC is mapped to the rule method it is checked with. Nothing is
evaluated yet. No dependency, proto, or npm package is added: the parser is
hand-written, first-party code.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| [Structuring Cloud Firestore Security Rules](https://firebase.google.com/docs/firestore/security/rules-structure) | Published Google documentation | `service cloud.firestore`, the `/databases/{database}/documents` root, nested `match` joining paths, single-segment and recursive wildcards and their version 1 / version 2 semantics (one-or-more at the end vs zero-or-more), the collection-group `/{path=**}/…` form, overlapping matches allowing when any allows, `read`/`write` splitting into `get`/`list` and `create`/`update`/`delete`, and `create` applying to writes to documents that do not exist and `update` to ones that do |
| [Security Rules language](https://firebase.google.com/docs/rules/rules-language) | Published Google documentation | `rules_version`, `allow` with and without a condition, and `function` declarations with parameters, `let` and `return` |
| [Securely query data](https://firebase.google.com/docs/firestore/security/rules-query) | Published Google documentation | That a query is checked with `list` |
| The vendored `google/firestore/v1/firestore.proto` | Public `googleapis` proto, already rowed | The RPC list the method mapping covers |

Four choices are Fireup's own, stated in `docs/local/README.md` and refused at
load rather than guessed: at most one recursive wildcard on a path (enclosing
blocks included), no wildcard name reused on one path, `match` nesting at most
100 deep, and one file per ruleset. RPCs no public
source assigns a method to (`ListCollectionIds`, `PartitionQuery`,
`ExecutePipeline`) are mapped to "unmapped", to be refused for an end user.

| Checklist item | #179 |
|---|---|
| No RE of proprietary binaries | Yes — the three public pages above and the vendored public proto; the Emulator Suite was neither run nor inspected, and no rules parser was read |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a — no new surface; the load path's 400 now carries parse errors |
| Undocumented behaviours deferred / listed unsupported | Yes — the four Fireup-local restrictions and the unmapped RPCs are stated above and in `docs/local/README.md`; conditions were not evaluated and `"enforced"` stayed `false` until enforcement landed |
| Independent-implementation blurb preserved where relevant | Yes — on `src/local/rules/mod.rs`, extended to the new modules |
| No production key material | n/a — nothing added |

### #180 — Firestore Security Rules enforcement

Loaded rules are enforced on the Firestore surface. Conditions and function
bodies are parsed at load into expressions, evaluated against `request`,
`resource` and the `match` wildcards, and every Firestore RPC passes the
documents it reads or writes through a gate before the store is touched. No
dependency, proto, or npm package is added: the expression parser and
evaluator are hand-written, first-party code.

#### What the implementation was written from

| Source | Status | How it was used |
|---|---|---|
| [Security Rules language](https://firebase.google.com/docs/rules/rules-language) | Published Google documentation | Operators and their precedence, `in` and `is`, paths with `$(...)`, `function` with `let` and `return`, the 20-deep function call limit, and no recursion |
| [Rules reference](https://firebase.google.com/docs/reference/rules/rules) (`rules.List`, `rules.Map`, `rules.String`, `rules.Path`, global functions) | Published Google documentation | The served methods (`size`, `hasAll`, `hasAny`, `hasOnly`, `concat`, `keys`, `values`, `get(key, default)`, `lower`, `upper`, `trim`), `int()`, `float()`, `string()`, `path()`, `debug()`, the type names `is` accepts, and that `error && false` is `false` and `error \|\| true` is `true` |
| [Writing conditions for Cloud Firestore Security Rules](https://firebase.google.com/docs/firestore/security/rules-conditions) | Published Google documentation | `request.auth`, `resource.data`, `request.resource.data` as the document after the write, `request.time`, `get()` and `exists()` with their path form and their 10 / 20 document limits |
| [Securely query data](https://firebase.google.com/docs/firestore/security/rules-query) | Published Google documentation | That rules are not filters — a query is refused, not trimmed |
| [Get started with Cloud Firestore Security Rules](https://firebase.google.com/docs/firestore/security/get-started) | Published Google documentation, already rowed | That server client libraries bypass rules, and that Datastore-mode access is governed by IAM rather than rules |
| `createMockUserToken` in the open-source `@firebase/util` (Apache-2.0) | Open source, public repository | The claim set `@firebase/rules-unit-testing` sends — an `exp` an hour after an `iat` of 0 — which is why `request.auth` does not check expiry |
| `@firebase/rules-unit-testing` 6.0.0 and `firebase` 13.5.1 (Apache-2.0) | Open source, run as clients | The enforcement smoke in the PR, installed and run in a scratch directory; nothing added to the repository |

Fireup-local choices, stated in `docs/local/README.md`: a query is checked
document by document rather than proved safe from its constraints; what is not
served yet evaluates to an error and so denies; `Bearer owner` is honoured only
from a loopback address; a batch may address one database; expressions nest at
most 100 levels, and brackets, calls and unary operators at most 32.

| Checklist item | #180 |
|---|---|
| No RE of proprietary binaries | Yes — the public pages above and open-source clients run as clients; the Emulator Suite was neither run nor inspected, and no rules evaluator was read |
| New deps/protos logged in this ledger | Yes — none added |
| For a REST/JSON surface: public sources named | n/a — no new surface; the load response's `"enforced"` is now `true` |
| Undocumented behaviours deferred / listed unsupported | Yes — `request.query`, `getAfter()`, `diff()`, `matches()`, timestamp and duration methods, `math.*` and the rest are listed as deferred in `docs/local/README.md` and deny when used |
| Independent-implementation blurb preserved where relevant | Yes — on `src/local/rules/mod.rs`, extended to the new modules |
| No production key material | n/a — nothing added |

### #181 — `@firebase/rules-unit-testing` smoke and fidelity docs

`scripts/smoke-local-rules.sh` starts `fireup local` and runs
`tests/local-smoke-rules/smoke.mjs`, which loads a ruleset and checks it with
Google's rules unit-testing library. CI runs it on every pull request. The
docs say what of the library works against Fireup and which rules features
are not served. No proto, server surface or Rust dependency is added.

#### What the work was written from

| Source | Status | How it was used |
|---|---|---|
| [Build unit tests](https://firebase.google.com/docs/rules/unit-tests) and [Test your Cloud Firestore Security Rules](https://firebase.google.com/docs/firestore/security/test-rules-emulator) | Published Google documentation | The workflow the smoke follows: `initializeTestEnvironment`, `authenticatedContext` / `unauthenticatedContext`, `withSecurityRulesDisabled`, `assertSucceeds` / `assertFails`, and `clearFirestore()` between tests |
| `@firebase/rules-unit-testing` 6.0.0 (Apache-2.0) | Open source, public repository; rowed above | Run as a client. Its published source names the requests it sends — the rules load, `Bearer owner`, the `clearFirestore()` `DELETE`, and `FIREBASE_EMULATOR_HUB` discovery — which is how the docs say which of them Fireup serves |
| `firebase` 13.5.1 (Apache-2.0) | Open source, public repository; rowed above | Run as a client. That `setDoc` and the other non-transactional writes travel over the streaming `Write` RPC is observed by running it, not read out of anything closed |

| Checklist item | #181 |
|---|---|
| No RE of proprietary binaries | Yes — public docs and open-source clients run as clients; the Emulator Suite was neither run nor inspected |
| New deps/protos logged in this ledger | Yes — the two test-only npm rows above; no proto, no Rust dependency |
| For a REST/JSON surface: public sources named | n/a — no new surface; the unserved `clearFirestore()` path is stated as unserved |
| Undocumented behaviours deferred / listed unsupported | Yes — the library calls that hang or are not served, and every deferred rules language feature, are listed in `docs/local/README.md`; the smoke asserts one of them (`request.query`) as a gap |
| Independent-implementation blurb preserved where relevant | Yes — unchanged |
| No production key material | n/a — nothing added; the smoke uses a `demo-` project id and the library's unsigned mock tokens |

## Compliance checklist, per phase

The PR checklist in `.cursor/rules/firebase-gcp-compliance.mdc`, answered as each
phase landed.

| Checklist item | Phase 0–2 | Phase L (#48) | Phase 3 (#52) | Phase 4 (#53) | PR #54 | PR #56 | PR #58 | Phase L.1 (#61) | PR #60 | Phase 2.1 (#67) | PR #65 | PR #70 | PR #72 | PR #75 | PR #80 | PR #124 | PR #126 | PR #129 | PR #130 | PR #132 | PR #134 | #139 | Recorded oracle |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---| --- | --- | --- | --- | --- | --- |------|
| No RE of proprietary binaries | Yes | Yes — public REST docs, `FIREBASE_AUTH_EMULATOR_HOST`, open-source clients | Yes — public Datastore protos + docs + `DATASTORE_EMULATOR_HOST` | Yes — docs and a demo only; nothing inspected | Yes — first-party tags, already-vendored public protos | Yes — licence text / audit only; no binaries inspected | Yes — the vendored `write.proto` comments, public `FieldValue` docs, open-source client as a client | Yes — public REST + email-action-link docs, and the open-source client SDK's published link parser; no page markup or asset reproduced | Yes — fixtures generated first-party from the public LevelDB log spec and already-documented `EntityProto` numbering; no Google fixture or export used | Yes — vendored public protos, public `Listen` reference, open-source client source | Yes — the SQL translation comes from the public "sort order of Firestore values" and query documentation plus the already-vendored public protos; nothing inspected, and no query planner behaviour reconstructed | Yes — the vendored `datastore.proto` comments only; the open-source client run as a client | Yes — public Google documentation only; the emulator was neither decompiled nor run, and every unverified cell is labelled `not documented` | Yes — no binary, proto, document, or third-party project was inspected at all; the change is a generated lock file and CI flags | Yes — the emulator **run** as a published binary over its public API, driven by Google's open-source client libraries; not decompiled, disassembled, binary-analysed, or unpacked, and nothing copied out of it. The method, version, and date are rowed above | Yes — the backlog checks are written from the public Datastore v1 protos and the open-source `@google-cloud/datastore` client, run as a client; the read-only commit expectation comes from Google's public [Datastore transactions page](https://cloud.google.com/datastore/docs/concepts/transactions). Nothing inspected | Yes — Google's public [Datastore transactions page](https://cloud.google.com/datastore/docs/concepts/transactions) and its [read-only sample](https://cloud.google.com/datastore/docs/samples/datastore-transactional-single-entity-group-read-only); the open-source `@google-cloud/datastore` client run as a client. Nothing inspected | Yes — `!=`, `IN`, `NOT_IN` and `OR` implemented from the vendored public `query.proto` (`PropertyFilter.Operator`, `CompositeFilter.Operator` and their "Requires" lists) and Google's public [Datastore queries page](https://cloud.google.com/datastore/docs/concepts/queries); checked with the open-source `@google-cloud/datastore` client. Nothing inspected | Yes — the per-element rule and the same-element rule for range filters are implemented from the two sentences and the `tag` examples on Google's public [Datastore queries page](https://cloud.google.com/datastore/docs/concepts/queries) (property filters; "Array values"); checked with the open-source `@google-cloud/datastore` client. Nothing inspected | Yes — the key order (path element by element; kind, then identifier; kinds and names by byte value; numeric ids numerically and before names) is implemented from the "keys are ordered by" passage of Google's public [Datastore queries page](https://cloud.google.com/datastore/docs/concepts/queries) ("Key filters"), and `__key__` as a property name from the vendored public `query.proto`; checked with the open-source `@google-cloud/datastore` client. Nothing inspected | Yes — `start_cursor`/`end_cursor`, `QueryResultBatch.end_cursor`/`skipped_cursor` and `MoreResultsType` implemented from the vendored public `query.proto`, and cursor-limit-offset use from Google's public [Datastore queries page](https://cloud.google.com/datastore/docs/concepts/queries#cursors_limits_and_offsets); checked with the open-source `@google-cloud/datastore` client. The cursor bytes are Fireup's own format, not production's. Nothing inspected | Yes — policy amendment only; no binaries touched | Yes — public docs + open-source clients as clients; recorder refuses emulator hosts |
| New deps/protos logged in this ledger | Yes | Yes (`base64`, `sha2`; no new protos) | Yes (`datastore.proto` + closure; `@google-cloud/datastore` test-only) | Yes — none added; the two npm client rows re-scoped to cover `demo/` | Yes — none added | Yes — none added; first-party SPDX corrected to Apache-2.0; audit linked | Yes — none added | Yes — none added, of any kind | Yes — none added | Yes — none added | Yes — none added | Yes — none added, of any kind | Yes — none added to the build; `cargo-llvm-cov` and the shields.io badge URLs are rowed as CI/docs tooling | Yes — none added and none moved; `Cargo.lock` itself and `cargo-deny` are rowed above, and the one advisory the lock file exposes is recorded there | Yes — none added to the build or the repository; the Temurin JRE and `firebase-tools` 15.35.0 are rowed as scratch-directory tooling | Yes — none added; the backlog reuses the already-rowed test-only `@google-cloud/datastore` | Yes — none added | Yes — none added; no new protos | Yes — none added | Yes — none added | Yes — none added | Yes — none added; policy noted above | Yes — SDK rows reused/re-scoped above; no new protos |
| For a REST/JSON surface: public sources named | n/a / prior phases | Yes | n/a (protos) | n/a | n/a | n/a — no new surface | n/a (protos) | Yes — the four sources are rowed in the Phase L.1 notes | n/a — binary export format, sources named above | n/a (protos) | n/a (gRPC/protos); the SQL is first-party and the value-ordering source is named in `src/local/query.rs` | n/a (protos) | n/a — no new surface; the comparison's sources are named in its own Sources table and above | n/a — no surface touched. Cargo's own published guidance to commit the lock file for a binary crate is the only source | n/a — no new surface; the measured auth rows were driven over the documented Identity Toolkit REST paths with the documented `Authorization: Bearer owner` emulator convention | n/a — no new surface; the one public page a backlog check rests on is named in the cell above and in its fixer issue | n/a (protos); the two public pages are named in the cell above and in the PR | n/a (protos) | n/a (protos) | n/a (protos) | n/a (protos) | n/a — no new surface | Yes — Identity Toolkit REST sign-in page named above |
| Undocumented behaviours deferred / listed unsupported | Yes | Yes — phone/MFA/`v2`/federated → `501` (OOB too, until PR #61) | Yes — GQL, aggregations, namespaces, cursors, transforms → `UNIMPLEMENTED` | Yes — the seed value-type gap is now stated accurately and demonstrated, not hidden | Yes — the gap is closed; namespaces still skipped, an unrestorable payload still refused | n/a | Yes — `maximum`/`minimum`, nested transform paths, and Datastore property transforms stay refused | Yes — `PHONE_VERIFICATION` → `501`; mail delivery stated as a non-goal rather than faked; the one-hour code lifetime and the landing route labelled as Fireup's own choices | Yes — the `numeric` negative-zero gap is stated in the fixture README and recorded in #62, not hidden | Yes — a `read_time` resume is refused per target; no resume tokens and no `ExistenceFilter`, both published in the matrix | Yes — every predicate the translation will not push is tabulated **with its reason** in `docs/local/README.md` and `src/local/postgres_filter.rs`, and falls back to the in-process engine rather than guessing. The `value_json` timestamp round-trip defect found on the way is recorded in #69, not hidden | Yes — nested mask paths and escaped property names stay `UNIMPLEMENTED`; an empty path and a non-`__key__` reserved name are `INVALID_ARGUMENT` | Yes — the four RPCs and the query/transform rows Fireup refuses are stated as refusals beside a reference implementation that serves them, not hidden | Yes — `RUSTSEC-2026-0258` in `h2` 0.3.27 is stated above with its path and the tonic 0.12 migration it needs, and recorded in #77, not hidden | Yes — and the four Fireup bugs the measurement exposed are stated in `COMPARISON.md` with the reference implementation's verbatim error rather than left for a user to hit; the 15 unmeasurable rows are labelled `[D]`, not scored | Yes — a backlog check that no public source backs is classed `by-design`, not filed as a bug (`docs/local/TRIAGE.md`); `readTime` reads stay refused | Yes — Firestore `Commit` still refuses a read-only transaction, since no public Firestore source permits it; a read-only Datastore commit with mutations stays `INVALID_ARGUMENT` | Yes — array-valued properties still match no property filter (stated in `docs/local/README.md`); `HAS_ANCESTOR` inside `OR` → `UNIMPLEMENTED`; the "comes first in `order_by`" rule is not enforced | Yes — ordering by an array-valued property still sorts the array as one value rather than by the page's smallest/greatest value, stated in `docs/local/README.md`; whether `!=` joins range filters in the same-element rule is not stated by the page, so it is matched on its own | Yes — the page names "ancestor path" first without saying how paths of different lengths compare; it is read as element by element, a key before its descendants, as the public Firestore reference order does, and stated in `docs/local/README.md`. A key filter value outside this database is refused rather than guessed at | Yes — the cursor encoding is opaque and Fireup's own; a cursor Fireup did not write is `INVALID_ARGUMENT`, and a cursor is not checked against the query it came from. `more_results` is `MORE_RESULTS_AFTER_LIMIT` only when the limit actually left entities out; both are stated in `docs/local/README.md` | Yes — divergence → unsupported is now an explicit rule | Yes — production/doc divergence → unsupported fixture, never copy production |
| Independent-implementation blurb preserved where relevant | Yes | Yes | Yes | Yes — and added to the top-level `README.md`, which previously had none | Yes — unchanged | Yes — retained in README licence section | Yes — unchanged | Yes — and the landing route's own response carries a "not a Google page" notice | Yes — unchanged | Yes — on `src/local/watch.rs` and the `Listen` row of `src/local/firestore.rs` | Yes — unchanged | Yes — unchanged | Yes — restated at the top of `COMPARISON.md`, with the trademark note; README unchanged | Yes — unchanged | Yes — restated at the top of `COMPARISON.md` and extended to describe the measurement method and the line it does not cross | Yes — stated at the top of `backlog.mjs` | n/a — no new surface | Yes — unchanged on `src/local/datastore.rs` | Yes — unchanged on `src/local/datastore.rs` | Yes — unchanged on `src/local/datastore.rs` | Yes — unchanged on `src/local/datastore.rs` | Yes — unchanged | Yes — unchanged |
| No production key material | n/a | Yes — unsigned tokens; no signing keys shipped | n/a | n/a — nothing added | n/a — nothing added | n/a — nothing added | n/a — nothing added | Yes — no signing key; the link's `apiKey` placeholder is a sentence, not a key-shaped string | n/a — nothing added | n/a — nothing added | n/a — nothing added | n/a — nothing added | n/a — nothing added | Yes — the lock file was checked for credentials, git dependencies, and local path dependencies; none present | n/a — nothing added; no credential was supplied to the emulator, the `demo-` project prefix keeps it from reaching a real service, and no billable Google service was called | n/a — nothing added | n/a — nothing added | n/a — nothing added | n/a — nothing added | n/a — nothing added | n/a — nothing added | Yes — sandbox credentials scoped as Paperclip secrets only; never committed or given to CI | Yes — CI holds none; recorder reads Paperclip secrets only; fixtures forbid tokens |
| Recorded-oracle cases cite a public doc; no raw production responses, tokens, or credentials committed | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | n/a | Yes — checklist item added; no cases recorded in #139 | Yes — catalog enforces citations; schema rejects tokens/raw fields; five bootstrap fixtures pending productionVerified |

## How to add a row

1. Name the crate, npm package, or proto path.
2. Record exact version or git commit of the upstream pin.
3. Record SPDX and link.
4. State use: generated stubs only / runtime / test client / docs.
5. Confirm NOTICE/COPYING obligations.
6. One-line decision (“public Apache-2.0 googleapis pin”).
