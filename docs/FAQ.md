# Fireup FAQ

## Querying and SQL

### Does Fireup include an SQL query engine?

No. Fireup does **not** ship an internal SQL parser, planner, or SQL API.

That is deliberate. Migrated tables and local-plane documents already live in
**PostgreSQL**. Query them with `psql`, pgAdmin, or any PostgreSQL client. See
[ADR 001](decisions/001-no-sql-query-engine.md).

### How do I run SQL against my data?

1. Import an export (`fireup import`) and/or run `fireup local` against the same
   database.
2. Connect with a standard PostgreSQL client (Compose defaults shown):

```bash
psql -h localhost -p 5433 -U fireup -d fireup_dev
```

3. Inspect schemas:

```sql
\dt fireup_data.*
SELECT * FROM fireup_data.cities LIMIT 10;
```

Document-plane rows written through `fireup local` live in
`fireup_local_documents` — see
[docs/local/END_TO_END.md](local/END_TO_END.md#step-6--sql-on-the-same-database).

### Can my app keep using the Firestore SDK and still use SQL?

Yes. Point the SDK at `fireup local` with the documented emulator host
variables, and point reporting tools at the same PostgreSQL URL. Same data, two
access paths — no second copy to sync. The README quickstart covers the SDK
switch.

### Will Fireup add a custom SQL engine later?

Only if real demand shows PostgreSQL cannot cover the use case. Tell us in
[Discussion #165](https://github.com/asakaxgit/fireup/discussions/165) or vote in
[Discussion #166](https://github.com/asakaxgit/fireup/discussions/166). The
re-assessment process and quarterly reminder are in
[reassessment-sql-query-engine.md](decisions/reassessment-sql-query-engine.md).
Until then, the answer is PostgreSQL.

### Why did an older spec mention a SQL Query Engine?

An early internal requirements draft listed a custom engine. The design that
shipped replaced it with direct PostgreSQL integration. `PROJECT_STATUS.md`
records Requirement 3 as *Not Implemented - By Design*; the ADR above is the
standing decision record.
