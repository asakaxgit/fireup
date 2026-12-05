# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Documentation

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
