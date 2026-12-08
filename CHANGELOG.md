# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Security

- Bump `serde_json` to 1.0.157 for RUSTSEC-2026-0649 / RUSTSEC-2026-0650.

### Added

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
