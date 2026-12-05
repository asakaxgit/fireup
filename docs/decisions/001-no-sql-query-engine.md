# ADR 001: No internal SQL query engine

**Status:** Accepted  
**Date:** 2026-01-14 (decision); documented 2026-12-05  
**Tracks:** [#19](https://github.com/asakaxgit/fireup/issues/19)

## Context

An early product spec asked Fireup to ship a custom `SQL_Query_Engine` that
would accept SQL against imported Firestore/Datastore data and translate it
internally. That requirement conflicted with the rest of the design: Fireup
already lands rows in real PostgreSQL tables (migrator) and, for the local data
plane, stores documents in PostgreSQL in a form that is legible to SQL.

Building a second query planner on top of that store would duplicate work
PostgreSQL already does, and would pull in parsing, planning, and dialect
surface that Fireup does not own.

## Decision

Fireup does **not** implement an internal SQL query engine.

Users query migrated and local-plane data with **PostgreSQL itself** — `psql`,
pgAdmin, BI tools, or any client that speaks the PostgreSQL wire protocol —
against the same database Fireup writes.

Application code that still speaks Firestore/Datastore continues to use the
published gRPC/REST APIs served by `fireup local`. Reporting, constraints, and
ad-hoc SQL run in PostgreSQL on the same connection string.

## Project scope and goals

Fireup's core jobs are:

1. **Migrate** managed Firestore/Datastore exports into reviewable PostgreSQL
   tables (`fireup import`).
2. **Serve** the published Firestore, Datastore, and Identity Toolkit surfaces
   locally over that store (`fireup local`).

A custom SQL dialect, planner, or wire-protocol SQL frontend is outside that
scope. The product promise is "real PostgreSQL you already know how to query,"
not "Fireup SQL."

## Technical trade-offs

| Concern | With a custom engine | With PostgreSQL only (chosen) |
|---|---|---|
| Complexity | Parser, planner, dialect, caching, another security surface | Reuse PostgreSQL; Fireup owns import + API fidelity |
| Performance | Would need to match or beat Postgres for the same rows | Planner, indexes, and stats already exist |
| Maintainability | Drift from Postgres SQL forever | Standard SQL clients and docs apply unchanged |
| User needs | One more tool to learn | Same `psql` / ORM / BI stack teams already use |
| Correctness | Easy to look correct while disagreeing with Postgres | One source of truth for relational queries |

The early spec also listed `sqlparser`, `rayon`, and `dashmap` for a query
engine that was never built. Those dependencies were removed once the decision
was recorded; see `PROJECT_STATUS.md` (*Documentation that was removed*).

## Alternatives considered

### In-database querying (PostgreSQL side) — chosen path

Import and local-plane rows live in PostgreSQL. Users connect with any standard
client. This is the default answer for every "how do I run SQL?" question.

### Export + external query tools

Users can also dump or replicate tables out of PostgreSQL into warehouses or
notebooks. Fireup does not need a built-in export-to-SQL-engine path for that;
PostgreSQL dump/replication tools already cover it.

### Custom minimal query layer

A thin subset (e.g. `WHERE`/`ORDER BY` over document JSON only) was considered.
It would still need a grammar, type coercion rules, and an answer for every
feature users expect next. The cost is high relative to pointing at Postgres,
and the result would still be "not quite SQL." Rejected.

## Related architectural decisions

- **PostgreSQL as the system of record** for both migrator tables (`fireup_data`)
  and the local document plane (`fireup_local_documents`).
- **No PostgreSQL wire-protocol server inside Fireup** — clients talk to a real
  Postgres instance (Compose or otherwise), not a Fireup-emulated SQL port.
- **Public API fidelity for SDKs** — Firestore/Datastore queries stay on the
  published gRPC surface via `fireup local`; relational SQL stays on Postgres.

## Consequences

- README, FAQ, and release notes must say clearly that there is no Fireup SQL
  engine, and show how to query via PostgreSQL.
- Feature requests for "Fireup SQL" are evaluated against this ADR; re-open the
  decision only with concrete demand that PostgreSQL cannot meet.
- Community intake and quarterly re-assessment live in
  [reassessment-sql-query-engine.md](reassessment-sql-query-engine.md), with
  Discussions [#165](https://github.com/asakaxgit/fireup/discussions/165) and
  [#166](https://github.com/asakaxgit/fireup/discussions/166).

## User-facing references

- [FAQ — querying](../FAQ.md)
- [Re-assessment process](reassessment-sql-query-engine.md)
- [README — PostgreSQL client connection](../../README.md#postgresql-client-connection)
- [PROJECT_STATUS.md — Requirement 3](../../PROJECT_STATUS.md)
