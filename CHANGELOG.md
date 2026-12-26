# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Security

- Bump `serde_json` to 1.0.157 for RUSTSEC-2026-0649 / RUSTSEC-2026-0650.

### Added

- Firestore Security Rules can be loaded into `fireup local`, with
  `--rules-file` at startup or per project with
  `PUT /emulator/v1/projects/{p}:securityRules` — the request
  `@firebase/rules-unit-testing`'s `loadFirestoreRules` sends — and read back
  with a Fireup-local `GET` of the same path. The caller is read from gRPC
  `authorization` metadata into a `RequestAuth`.
- `fireup local` parses a loaded Firestore Security Rules file and refuses one
  that does not parse — with its line and column — instead of storing it. The
  parsed `match` tree finds the `allow` statements that apply to a document
  path and method, with `{id}` and `{path=**}` wildcards bound under
  `rules_version` `'1'` and `'2'` semantics, and each Firestore RPC is mapped
  to the rule method it will be checked with.
- `fireup local` enforces loaded Firestore Security Rules. A project with rules
  serves a Firestore request only where an `allow` statement permits it and
  answers `PERMISSION_DENIED` otherwise, before a denied write reaches the store
  or a denied document is returned; a project without rules stays open. Reads,
  queries (refused whole when any result is denied), `Listen` targets, commits,
  batch writes and the single-document RPCs are all checked. Conditions are
  parsed at load and evaluated with `request.auth`, `request.resource`,
  `resource`, comparisons, `&&` `||` `!` `in` `is`, `get()` / `exists()`, and
  declared functions; what is not served yet evaluates to an error and denies,
  and is listed in `docs/local/README.md`. `Bearer owner` bypasses rules only
  from a loopback address, an ID token is checked against the project the
  request names, and a token whose `sub` and `user_id` disagree is refused.
  The Datastore surface does not consult rules.
- `scripts/smoke-local-rules.sh` drives `fireup local`'s Security Rules with
  Google's `@firebase/rules-unit-testing`, and runs on every pull request as
  the `security rules (rules-unit-testing)` CI job. `docs/local/README.md`
  says which of the library's calls work, which hang (`setDoc` and the other
  calls the web SDK sends over the streaming `Write` RPC) and which are not
  served (`clearFirestore()`), and lists the unsupported language features in
  one place; `COMPARISON.md` no longer says Fireup has no Security Rules.
- `fireup shadow`, a proxy for testing Fireup on an application's real
  traffic. It forwards each Firestore and Datastore gRPC call to the primary
  backend and answers with the primary's response. It sends the same call to
  the shadow, normally `fireup local`, and reports every call where the two
  answers differ: as a `warn` log line, and with `--report` as a JSON Lines
  file. Transaction ids, page tokens and Datastore cursors are paired between
  the two sides, so transactions and paging work on both. Answers are compared
  without times, versions, server timestamps or allocated ids. `Listen` and
  `Write` are passed through unshadowed, and HTTP/1.1 is relayed to a
  plaintext primary. The primary can be production Firestore:
  `--primary https://firestore.googleapis.com` dials TLS, and
  `--primary-token-command` gives the primary a real access token that the
  shadow never sees. See `docs/local/SHADOW.md`.
- `tests/recorded-oracle/live-export-diff.mjs` reads the seeded dataset back
  from Firestore with batched reads and compares each field against its
  PostgreSQL column. `live-export-seed.mjs --emulator` seeds the Firestore
  emulator instead, and only accepts a `demo-` project. Together they run the
  interim check in `docs/local/LIVE_EXPORT_VALIDATION.md`. On 2026-12-08, an
  export written by `cloud-firestore-emulator` v1.22.0 passed all 15 validator
  checks (260 documents, 3 kinds, 40/100/120 rows) and matched 1180 of 1180
  fields. The managed-export run that the production claim depends on has not
  run yet.
- `scripts/live-export-validate.sh` runs `fireup validate`, `analyze` and
  `import` over a downloaded managed export. It asserts per-kind document
  counts, and it checks PostgreSQL row counts with `psql` instead of relying on
  Fireup's own summary. `tests/recorded-oracle/live-export-seed.mjs` seeds the
  fixed synthetic dataset those counts come from. Capture steps:
  `docs/local/LIVE_EXPORT_VALIDATION.md`. Not run against a live export yet:
  managed export needs billing, and the oracle sandbox has none. Import stderr
  stays private so PostgreSQL DETAIL lines with row values never reach the
  pasteable harness output.

### Documentation

- Added `docs/RELEASE_CHECKLIST.md`: the version plan (`0.1.0-rc.N`
  candidates as GitHub pre-releases, then `0.1.0` on crates.io), the
  release-cut checklist, and the non-goals. `0.1.0` is gated on a passing live
  export.
- Recorded **ADR 001: No internal SQL query engine** — Fireup does not implement
  a custom SQL parser/planner; users query imported and local-plane data with
  PostgreSQL. See `docs/decisions/001-no-sql-query-engine.md`, `docs/FAQ.md`,
  and the README PostgreSQL section.
- Clarified the migrator feature list so "SQL query support" means querying
  real PostgreSQL tables, not a Fireup-owned SQL engine.
- Enabled GitHub Discussions and opened intake threads
  [#165](https://github.com/asakaxgit/fireup/discussions/165) /
  [#166](https://github.com/asakaxgit/fireup/discussions/166); added
  `docs/decisions/reassessment-sql-query-engine.md` and a quarterly reminder
  workflow.
