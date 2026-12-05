# Re-assessing the no-SQL-engine decision

Companion to [ADR 001](001-no-sql-query-engine.md). This is the intake and
cadence for deciding whether Fireup should ever ship a custom SQL surface.

## Intake

| Channel | Purpose |
|---|---|
| [Discussion #165](https://github.com/asakaxgit/fireup/discussions/165) | Free-form use cases that PostgreSQL does not cover |
| [Discussion #166](https://github.com/asakaxgit/fireup/discussions/166) | Lightweight poll of preferred query path |
| GitHub Issues labeled `enhancement` | Concrete feature requests (link the discussion when filing) |

Do **not** treat a single anecdotal request as enough to reopen ADR 001.
Prefer several concrete workloads that fail with standard PostgreSQL access.

## What “emerging requirements” means

When reviewing intake, record for each signal:

1. **Workload** — what the user needs to query or report
2. **Gap** — why PostgreSQL clients / existing docs are insufficient
3. **Alternatives already tried** — `psql`, BI, dump/replicate, SDK path
4. **Severity** — blocks migration, slows reporting, or nice-to-have

A short summary belongs in the quarterly re-assessment issue (below). Raw
discussion threads stay the source of truth; do not copy tokens or private
data into the summary.

## Cadence

A scheduled workflow opens a **quarterly re-assessment issue** on the 1st of
January, April, July, and October (UTC). Manual runs use
`workflow_dispatch` on `.github/workflows/query-engine-reassessment.yml`.

Each quarterly issue should:

1. Link Discussions #165 and #166 (and any newer intake)
2. Summarize new signals since the previous quarter (or “none”)
3. Conclude with one of: **keep ADR 001**, **improve docs/examples only**,
   or **open a design spike** (with a linked issue)

## Decision bar to reopen ADR 001

Reopen only when:

- Multiple independent users hit the same gap, **and**
- The gap cannot be fixed with documentation, examples, or PostgreSQL-side
  tooling, **and**
- A thin helper or external tool is clearly worse than owning a Fireup SQL
  surface

Otherwise keep ADR 001 and close the quarterly issue as “no change.”
