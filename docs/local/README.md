# `fireup local` — local Firestore, Datastore, and Firebase Auth data plane

Fireup serves Google's **published** `google.firestore.v1` and
`google.datastore.v1` gRPC APIs plus a subset of the **published** Identity
Toolkit REST API on one local port. Official client SDKs can point at them with
`FIRESTORE_EMULATOR_HOST`, `DATASTORE_EMULATOR_HOST`, and
`FIREBASE_AUTH_EMULATOR_HOST`. Firestore and Datastore share the same in-memory
or PostgreSQL document store (kinds map to collections). Auth accounts live in a
separate store. The [fidelity matrix](#fidelity-matrix) says exactly what is
served and what is refused.

For the workflow that joins this to the migrator — a managed export becoming
normalized SQL tables *and* a live Firestore API on one PostgreSQL database —
see [`END_TO_END.md`](END_TO_END.md), or run it:
`scripts/demo-export-to-sql.sh`.

This is an independent implementation of public API contracts. It is **not** the
Firebase Emulator Suite, is **not** affiliated with Google, and contains no code
or behaviour derived from proprietary Google binaries. See
`.cursor/rules/firebase-gcp-compliance.mdc` and
`docs/licenses/FIREBASE_GCP_LOCAL.md`.

## Run it

```bash
cargo run --bin fireup -- local              # 127.0.0.1:4589, in-memory
cargo run --bin fireup -- local --port 9000  # another port
cargo run --bin fireup -- local -v           # per-RPC debug logging

# Durable: documents live in PostgreSQL and survive a restart.
cargo run --bin fireup -- local \
  --postgres-url postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev
```

Then, in your app:

```bash
export FIRESTORE_EMULATOR_HOST=127.0.0.1:4589
export DATASTORE_EMULATOR_HOST=127.0.0.1:4589
export FIREBASE_AUTH_EMULATOR_HOST=127.0.0.1:4589   # same port
```

Any official SDK (Node, Python, Go, Java, Admin SDKs) honours those variables and
will talk plaintext to Fireup instead of production.

### Flags

| Flag | Default | What it does |
|---|---|---|
| `--host` | `127.0.0.1` | Bind address. Loopback by default: there is no auth. |
| `--port` | `4589` | The one port. gRPC and HTTP share it. |
| `--postgres-url` | *(unset)* | Store documents **and accounts** in PostgreSQL instead of memory. |
| `--project-id` | `fireup-local` | Project the data plane answers for. |
| `--database-id` | `(default)` | Firestore's default database is literally `(default)`. Datastore clients use `""` for the same database. |
| `--enable` | `firestore`, `datastore`, `auth` | Services to serve. Repeatable; closed set, so a typo is an error. |
| `--max-connections` | `5` | PostgreSQL pool size. |
| `--rules-file` | *(unset)* | Firestore Security Rules to load for `--project-id` at startup, enforced on Firestore requests to it — see [Security Rules](#security-rules). |

All three services are on by default. `--enable firestore` alone serves neither
Datastore nor Auth, and a request to a disabled service says so rather than
answering a bare `404`.

An unreachable `--postgres-url` is a **hard error**, not a fallback to memory:
silently serving an empty in-memory store would be indistinguishable from data
loss.

### One port, two protocols

gRPC clients speak HTTP/2; `curl`, humans, container health checks, and the
Firebase Auth SDKs speak HTTP/1.1 to the same port. The server tells them apart
by the HTTP/2 connection preface.

```bash
curl http://127.0.0.1:4589/          # service discovery
curl http://127.0.0.1:4589/health    # health; asks the store, so it fails when the DB is gone
```

`/` and `/health` are read-only — anything but `GET`/`HEAD` on them answers
`405`. The auth endpoints under `/identitytoolkit.googleapis.com/`,
`/securetoken.googleapis.com/` and `/emulator/v1/` take `POST`, `GET` and
`DELETE` as the published contract specifies.

Request bodies must carry `Content-Length`; `Transfer-Encoding: chunked` is
refused with a `400` naming what to send instead, rather than being mis-read as
JSON.

## Docker Compose

`docker-compose.yml` runs `fireup-local` beside the existing Postgres service:

```bash
docker compose up -d postgres fireup-local
curl http://127.0.0.1:4589/health
export FIRESTORE_EMULATOR_HOST=127.0.0.1:4589
export FIREBASE_AUTH_EMULATOR_HOST=127.0.0.1:4589
```

The container stores documents and accounts in the Compose Postgres, so
`docker compose restart fireup-local` keeps the data. Its health check asks
`GET /health` over the real port, so it only reports healthy when the database
is reachable too.

## Seeding from an export

```bash
fireup local seed --backup-file ./export \
  --postgres-url postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev \
  --project-id my-project
```

Seeding reuses the same export parser as `fireup import`, so there is one
implementation of the export format. Writes are upserts: seeding twice is the
same as seeding once. If any document could not be written, the command prints
each reason and **exits non-zero** — a partially seeded store looks identical to
a complete one from the outside, so it is not reported as success.

Two things worth knowing:

- **Datastore value types survive.** JSON has no native form for a blob,
  timestamp, geo point, or key reference, so the shared export parser decodes
  those into a *tagged map* — `{"__fireup_type__": "timestamp", "rfc3339":
  "…"}`, the tags defined in [`src/types.rs`](../../src/types.rs). Seeding reads
  the same tags and restores `bytesValue`, `timestampValue`, `geoPointValue`, and
  `referenceValue`, so an SDK reads a
  `Bytes`/`Timestamp`/`GeoPoint`/`DocumentReference` — the document-plane
  counterpart of `fireup import` reading those tags to produce `bytea`,
  `timestamptz`, `point`, and `text`. Dispatch is on the tag and never on a
  string's shape: a document holding the literal text of a date holds a string.
  A map carrying an unknown `__fireup_type__` value stays a `mapValue`; a tagged
  value whose payload cannot be restored fails its document rather than seeding
  as something else. See
  [`END_TO_END.md`](END_TO_END.md#what-seeding-does-with-datastore-value-types).
- Datastore entities in a non-default **namespace** are skipped, not merged:
  two namespaces can hold the same key path, and mapping both onto one document
  name would silently overwrite data. A key reference *into* another namespace is
  refused for the same reason.

### Why port 4589

`4589` is free of the common collisions: Google's Firebase emulator defaults
(8080 Firestore, 4000 UI) and floci-gcp's single port (4588). Fireup sitting at
4589 means you can run it beside either without an argument about ports.

## Fidelity matrix

What `fireup local` answers, and what it refuses. The rule throughout: **an
unsupported feature is an explicit error, never a wrong answer.** Every refusal
is a gRPC `UNIMPLEMENTED` (or `INVALID_ARGUMENT` for a malformed request) whose
message names the missing piece, so an SDK failure reads as a clear gap instead
of a hang, a protocol error, or — worst — a plausible-looking wrong result.

Every row below is checked, not just written down:
[`tests/conformance/`](../../tests/conformance/README.md) drives one probe per
row with the official SDKs, and `cargo test --test fidelity_matrix_tests` fails
if this table and that suite stop agreeing. Each row's stable id is its entry in
[`tests/conformance/matrix.json`](../../tests/conformance/matrix.json). On every
pull request the official-SDK smoke suites must also prove each row, or list it
as a tracked gap; see [Fidelity matrix coverage](#fidelity-matrix-coverage).
See [Tests](#tests).

For the same rows set beside Google's Firebase Emulator Suite and the production
service, see [`COMPARISON.md`](COMPARISON.md) — most of whose emulator cells are
measured by running the same probes against it
([`measurements/`](measurements/README.md)). Two rows in the table below are
known to be **wrong in Fireup's favour**, found that way: Fireup accepts an
`order_by` with a term after `__name__`, and serves a descending `__name__`
scan, where the emulator and production Firestore both reject them. Both have
follow-up issues; the comparison quotes the emulator's verbatim error.

### RPCs

All 17 RPCs of `google.firestore.v1.Firestore`. The first 12 marked **served**
are the v1 surface frozen in the `firestore-v1-contract` document on
[#45](https://github.com/asakaxgit/fireup/pull/45); `Listen` was added in Phase 2.1
([#67](https://github.com/asakaxgit/fireup/pull/67)).

| RPC | Status | Notes |
|---|---|---|
| `GetDocument` | served | Default consistency or inside a transaction. `read_time` refused. |
| `ListDocuments` | served | Name order; paged by resume token; `show_missing` supported; `collection_id` may be empty to span every collection under the parent. `order_by` refused. |
| `CreateDocument` | served | 20-character auto ids; `ALREADY_EXISTS` enforced inside the write, not by a check before it. |
| `UpdateDocument` | served | `update_mask` merge, `current_document` preconditions. The contract carries no transforms on this RPC — an SDK's `update()` with a `FieldValue` sentinel goes to `Commit`. |
| `DeleteDocument` | served | Idempotent. |
| `BatchGetDocuments` | served | The read path gRPC SDKs actually use. Transactions and `new_transaction` supported; `read_time` refused. |
| `BeginTransaction` | served | Read-write and read-only. Read-only *at a `read_time`* refused. |
| `Commit` | served | **Atomic.** Transactional commits verify the transaction's read set. Serves [field transforms](#field-transforms). |
| `Rollback` | served | Spends the token; rejects an unknown one. |
| `RunQuery` | served | See the query matrix below. Transactions and `new_transaction` supported; `read_time` and `explain_options` refused. |
| `BatchWrite` | served | Deliberately **not** atomic, per the API: one status per write. Serves [field transforms](#field-transforms). |
| `ListCollectionIds` | served | Paged by resume token. `read_time` refused. |
| `Listen` | served | Document and query watches. See the listener matrix below. |
| `Write` (streaming) | `UNIMPLEMENTED` | `Commit` is the write path SDKs use. |
| `RunAggregationQuery` | `UNIMPLEMENTED` | `count()`/`sum()`/`average()`. |
| `PartitionQuery` | `UNIMPLEMENTED` | Parallel-scan partitioning, for data-pipeline clients. |
| `ExecutePipeline` | `UNIMPLEMENTED` | Out of scope. |

### Queries

A query is compiled before any document is read, so an unsupported shape fails
immediately rather than after a scan.

| Feature | Status |
|---|---|
| `where()` with `==`, `!=`, `<`, `<=`, `>`, `>=` | served |
| `where()` with `in`, `not-in`, `array-contains`, `array-contains-any` | served |
| `IS_NULL` / `IS_NOT_NULL` / `IS_NAN` / `IS_NOT_NAN` | served |
| `AND` and `OR` composite filters, nested | served |
| `orderBy()`, ascending and descending, several terms | served |
| `limit()`, `offset()` | served |
| `select()` projection, including keys-only (`__name__`) | served |
| `limitToLast()` | served — the SDK flips the order and reverses client-side |
| Filtering and ordering on `__name__` | served — ascending; a *lone* descending key scan is `FAILED_PRECONDITION`, as in Firestore |
| Collection group queries (`all_descendants`) | served — every collection of that id below the request's parent |
| Cursors (`startAt`/`startAfter`/`endAt`/`endBefore`) | served, including `startAfter(documentSnapshot)` paging |
| Nested field paths (`a.b`) in filters, orders, projections, and read masks | served, with `` `a.b` `` for a field whose name contains a dot |
| Nested field paths in an `update_mask` | `UNIMPLEMENTED` — a mask writes whole top-level fields |
| A top-level `update_mask` path the write does not carry | served — the field is **deleted**, which is how `FieldValue.delete()` reaches the wire |
| A collection group query with no collection id | `UNIMPLEMENTED` — name the collection to scan |
| Vector search (`find_nearest`) | `UNIMPLEMENTED` |
| Aggregations (`count()`, `sum()`, `average()`) | `UNIMPLEMENTED` |

### Query semantics worth knowing

These are the places where a query engine can look like it works and quietly be
wrong. Fireup implements the published Firestore behaviour for each:

- **A document without the filtered field never matches.** Firestore queries are
  index lookups, and a document with no value for a field has no index entry.
- **A document without an ordered field is absent from the results** — not
  sorted to one end.
- **An inequality does not cross types.** `where('age', '>', 5)` does not return
  a document whose `age` is `"old"`, even though strings sort after numbers.
- **`== NaN` never matches.** `IS_NAN` is the only way to select it. In sort
  order, `NaN` comes before every other number.
- **Integers and doubles compare numerically**, so `31` and `31.0` are one value.
- **An inequality filter appends its field to `orderBy`** before `__name__`, in
  the direction of the last explicit term (ascending when there is none). A
  bare `where('v', '>', 0)` therefore returns documents in `v` order, not name
  order — the public StructuredQuery normalisation rule, not a Fireup
  convenience. Missing inequality fields that are already named in `orderBy`
  are not duplicated; several unordered inequality fields are appended in
  lexicographical field-path order.
- **`__name__` is appended to every `orderBy`** in the direction of the last
  explicit term, so results have a total order instead of depending on the
  order documents came out of the store. Cursors are positions in this
  *effective* order (explicit terms, then appended inequality fields, then
  `__name__`).
- **An `order_by` term after `__name__`** is `INVALID_ARGUMENT` — *order by
  clause cannot contain more fields after the key*. The key is the tie-breaker
  that makes the order total, so nothing after it can change a result, and
  Firestore refuses the shape rather than ignoring the dead term. It is easy to
  send without meaning to: `@google-cloud/firestore` appends the implicit order
  on an inequality field *after* an explicit one, so
  `.where('v', '!=', null).orderBy('__name__')` builds it. Drop the explicit
  `orderBy('__name__')` — the SDK adds the key itself.
- **A duplicate non-key `order_by` field** is `INVALID_ARGUMENT` — *order by
  clause cannot contain duplicate fields \<field\>*. A lone `orderBy('v')`
  beside a `v` inequality is still legal: the appended inequality term does not
  count as a second occurrence of the explicit field. Duplicate `__name__` is
  covered by the key-terminal rule above.
- **A lone descending key scan** — an `order_by` of nothing but `__name__`
  descending — is `FAILED_PRECONDITION`: *Firestore does not support descending
  key scans*. A descending `__name__` *after* an explicit term is served, which
  is what `orderBy('v', 'desc')` compiles to, so this costs nothing but
  `orderBy(FieldPath.documentId(), 'desc')` on its own.
- **A cursor is a position, not a filter.** Its values line up positionally
  with the leading `orderBy` terms, so `startAfter(31)` skips *every* document
  whose first sort value is `31`, not just one of them. Passing a whole
  document snapshot sends one value per term plus the document's name, which
  is what makes `startAfter(lastDoc)` page without repeating or dropping a tie.
  A cursor longer than the order, a cursor with no values, and a `__name__`
  position that is not a `referenceValue` are all `INVALID_ARGUMENT`.
- **Cursors are applied before `offset` and `limit`**, so the two compose:
  the cursors choose the range and the offset/limit page within it.
- **A field path walks into maps only.** `tags.0` addresses the `0` key of a
  map called `tags` and matches nothing when `tags` is an array — Firestore
  field paths do not index into arrays.
- **A dot in a field path is structure, not a name.** `a.b` means "the `b`
  inside `a`"; a field literally called `a.b` is addressed as `` `a.b` ``, and
  the two never match each other's documents.
- **A projection or read mask on a nested path keeps the nesting.** Selecting
  `address.city` returns an `address` map holding only `city`, not a flattened
  `address.city` key and not the whole of `address`.
- **A collection group query is scoped to the request's parent.** Below the
  database root it spans every matching collection at any depth; below a
  document it spans only that document's descendants.

### Field transforms

A `FieldValue` sentinel reaches the server as a `DocumentTransform.FieldTransform`
on the write — either in a write's `update_transforms` or as a transform-only
`transform` write. The value is computed **inside the same store transaction as
the write**, against the document that write's own mutation just produced, so
ten concurrent `increment(1)` calls end at ten rather than at one.

| Transform | SDK spelling | Status |
|---|---|---|
| `set_to_server_value: REQUEST_TIME` | `FieldValue.serverTimestamp()` | served |
| `increment` | `FieldValue.increment(n)` | served |
| `append_missing_elements` | `FieldValue.arrayUnion(…)` | served |
| `remove_all_from_array` | `FieldValue.arrayRemove(…)` | served |
| `maximum` / `minimum` | no SDK surface emits them | `UNIMPLEMENTED` |
| Nested field path (`a.b`) on a transform | `update({'a.b': …})` | `UNIMPLEMENTED` — a transform writes a whole top-level field, the same limit as an `update_mask`. Reads *do* support nested paths. |

Each write's `WriteResult.transform_results` reports the value each transform
resolved to, in order, so a client reads the new counter off the commit instead
of with a second round trip. The array transforms report `null` there, as the
contract specifies.

The semantics come from the comments on `DocumentTransform.FieldTransform` in
the public `write.proto`, including the parts that are easy to get quietly
wrong:

- **A transform runs after the mutation it rides on.** `set()` replaces the
  document first, so `set({n: increment(5)})` on a document whose `n` was `10`
  stores `5` — the replace cleared the field before the transform read it. A
  masked `update()` leaves the field alone, so `n` becomes `15`.
- **`increment` on a missing field, or on one holding a string, sets it** to the
  operand rather than failing.
- **A double on either side makes the sum a double**; two integers stay an
  integer, and integer overflow resolves to the largest-magnitude integer of
  that sign instead of wrapping.
- **An `increment` operand that is not a number is `INVALID_ARGUMENT`**, checked
  before any write in the batch applies.
- **The array transforms treat a missing or non-array field as the empty
  array**, so `arrayRemove` on a string field leaves `[]`, not the string.
- **Array elements compare across numeric types** (`3` and `3.0` are one
  element) and, unlike an equality *filter*, `NaN` equals `NaN` and `null`
  equals `null`. A repeated input element is appended once.
- **`serverTimestamp()` has millisecond precision**, per the contract, and every
  field transformed in one commit gets the same value. That makes it no later
  than — and usually a fraction of a millisecond before — the document's
  `update_time`.

### Query pushdown (Postgres only)

With `--postgres-url`, a query's equality and range predicates are translated
into SQL so the database returns the rows that could match instead of the whole
collection. It applies to both query reads — one collection, and the collection
group form that spans every matching collection below the parent — and to both
read paths: `RunQuery`, and the per-change re-evaluation of a `Listen` query
target. The in-memory store does not do this and reads everything.

**It cannot change an answer.** The translation is *sound, not exact*: it must
keep every row the query could match, and is free to keep rows the query will
then reject. The in-process engine runs afterwards either way and has the only
vote on the result, so the two backends cannot drift apart — and a predicate
that cannot be translated faithfully is simply not translated. The differential
test in [`tests/local_query_pushdown_tests.rs`](../../tests/local_query_pushdown_tests.rs)
runs every query shape both ways against a real database and requires identical
answers.

Pushed into SQL:

| Predicate | On |
|---|---|
| `==`, `in` | `null`, booleans, numbers, timestamps, strings, bytes, references, geo points, `__name__` |
| `<`, `<=`, `>`, `>=` | numbers, booleans, strings, references, timestamps, `__name__` |
| `IS_NULL`, `IS_NAN` | any field (exactly) |
| `IS_NOT_NULL`, `IS_NOT_NAN` | any field (narrowed to "the field is present") |
| `orderBy()` | as "the document carries the sort field", which excludes the rest |
| `AND` | if any child is pushable |
| `OR` | only if *every* child is pushable |

All of the above work on a nested path (`profile.plan`) as well as a top-level
field: the translation walks the stored map shape, one
`-> 'mapValue' -> 'fields'` hop per extra segment, rather than looking for a
field whose name contains a dot.

Still filtered in the server process — these read the collection (or the part of
it an `AND` sibling narrowed) and decide in Rust:

| Case | Why |
|---|---|
| `!=`, `not-in` | Negating an approximate translation is not sound, and neither is selective enough to be worth an exact one. |
| `array-contains`, `array-contains-any` | Firestore compares elements by value, where `1` equals `1.0`; JSONB containment compares them as written. |
| `==` on an array or map value | Same reason, applied at every depth inside the value. |
| `<`/`>` on bytes | Stored base64, which does not sort like the bytes it encodes. |
| `<`/`>` on null, geo points, arrays, maps | No cheap SQL ordering, and no real query uses them. |
| `OR` with one unpushable branch | That branch could match any row, so the whole `OR` could. |
| `limit()`, `offset()`, cursors | All three are positional, resolved against the ordered result the pre-filter has already fed, so there is no way to know which rows they would keep. |

#### The Datastore surface pushes down too

`RunQuery` has its own filter language, so there was nothing for it to forward
until that language was translated into the same compiled predicate — a
Datastore `Filter` is a different type from the `Predicate` a pre-filter
carries. [`datastore_filter.rs`](../../src/local/datastore_filter.rs) is that
translation, and it reuses the SQL above unchanged:

| Datastore filter | Pushed |
|---|---|
| `=`, `<`, `<=`, `>`, `>=` on a plain property name | yes, widened to also keep every entity whose property is an array, whose elements only the evaluator can test |
| `AND` of those | yes |
| `AND` with one untranslatable term | the translatable terms are, and the whole filter still decides in process |
| `IN` with an array of candidates | yes, with the same array widening |
| `OR` whose every branch translates | yes |
| `OR` with one untranslatable branch | no — that branch could match any entity, so dropping it would drop them |
| `HAS_ANCESTOR` | it chooses *which* collection to read rather than narrowing one, so it is not a predicate |
| `NOT_IN`, `!=` | no — a negation keeps nearly every entity, and the PostgreSQL pushdown declines the Firestore spellings of both anyway; they are evaluated in process |
| A property *path* (`a.b`), an escaped property name | no |
| `__key__` | no — a key orders by path element, numeric ids as numbers and before names, which the document name's string order does not follow (`10` sorts before `9`); evaluated in process |

Two things about the shape of that work are worth knowing:

- **A Datastore `order` does not become a `required_fields` entry**, unlike the
  Firestore side. Firestore excludes a document that has no value for a sort
  field, which is what lets its pre-filter demand the field be present;
  Datastore instead *orders* an entity missing the property first. Copying the
  Firestore spelling would have dropped those entities from the answer.
- **The value comparator is shared; the evaluator deliberately is not.** The
  Datastore evaluator used to compare two values with a function whose
  fall-through arm returned "equal" for every type pair it did not name, so
  `priority = 3` matched an entity whose `priority` was a string, a blob, or a
  list. That also made pushing down `=`, `<=` and `>=` unsound, because the
  translated predicate would have dropped rows the evaluator was still keeping.
  Property comparison now goes through the same partial order a `Predicate` is
  evaluated with, which fixes it — real Datastore returns none of those
  entities either. What is *not* shared is the evaluation: `RunQuery` still
  answers with its own evaluator rather than with the translated predicate, so
  the two stay independent implementations and the differential test has
  something to catch. See `tests/local_datastore_pushdown_tests.rs` for the
  mutations that confirm it does.

#### Where the speedup actually comes from

Two separate effects, worth keeping apart because they kick in at different
sizes:

1. **Fewer rows shipped and decoded.** This is most of it. Decoding a row's
   JSONB back into a `Document` is the expensive part of a collection read, and
   a filtered scan skips that for every row that cannot match. Reproduce with
   `cargo run --release --example pushdown_scale` against a test database: with
   20,000 documents in one collection, a 1-in-1000 equality reads 20 rows
   instead of 20,000 and a 1-in-7 equality reads 2,857. On the development box
   that was roughly **4–10× less wall clock** depending on selectivity; the row
   counts are the part that does not vary.
2. **An index seek**, once the collection is big enough to be worth one. The
   schema carries a GIN index on `fields`, and the `@>` spelling of equality is
   what lets the planner use it. At 20,000 rows it still chooses a sequential
   scan — correctly, since scanning is cheaper than the index at that size — and
   at 200,000 rows it switches to a bitmap index scan on
   `fireup_local_documents_fields_idx`. So effect 1 is what you get at small
   volumes and effect 2 arrives on its own later.

Range comparisons are JSONB expressions and are not indexed at all; they get
effect 1 only. Per-field expression indexes would fix that and are deliberately
not created — the server cannot know which fields a project queries, and
guessing would cost every write.

### Realtime listeners (Phase 2.1)

`Listen` is served well enough for `onSnapshot()` in the official SDKs. A target
is validated when it is added, and one this server cannot serve comes back as a
`TargetChange` of type `REMOVE` carrying the cause — the contract's per-target
error channel — so a bad target does not take down the other listeners a client
multiplexed onto the same stream.

| Feature | Status |
|---|---|
| `DocumentsTarget` (watch named documents) | served |
| `QueryTarget` with any query shape from the matrix above | served — it is the same compiled query `RunQuery` uses |
| `QueryTarget` over a collection group (`all_descendants`) | served — the watch covers that collection at any depth below the parent |
| `DocumentChange` / `DocumentDelete` / `DocumentRemove` | served, and distinguished |
| `TargetChange` `ADD` / `CURRENT` / `REMOVE` / `RESET` / `NO_CHANGE` | served |
| `Target.once` | served — the target retires as soon as it is `CURRENT` |
| `Target.target_id = 0` (server assigns one) | served |
| `RemoveTarget` | served |
| `Target.resume_token` | ignored; the target re-snapshots (see below) |
| `Target.read_time` (resume at a point in time) | `UNIMPLEMENTED` |
| `ExistenceFilter` / `Target.expected_count` | not sent; a client gets full changes instead |

What to know before trusting a listener here:

- **The feed is in-process.** A change reaches a listener because it passed
  through *this process's* store. With `--postgres-url`, a document written by a
  second `fireup local`, by `psql`, or by any other client of the same database
  does **not** wake these listeners, because nothing polls the table. Single
  process — which is what a local SDK test is — is complete.
- **A query target is re-evaluated on every change to its collection.** That is
  what makes `limit`, `offset`, cursors, and `orderBy` correct: a write that cannot
  affect a limited result set produces no change, where matching each write
  against the filter alone would wrongly report it. It also means a watched
  collection is rescanned per change, which is fine for development volumes and
  is not how production Firestore does it. The rescan goes through the same
  [query pushdown](#query-pushdown-postgres-only) as `RunQuery`, so with
  `--postgres-url` it reads the target's filtered rows rather than the whole
  collection — the read that most needs narrowing, being one per write per
  listener rather than one per request.
- **No resume tokens are issued.** Every `TargetChange` carries an empty
  `resume_token`, so an SDK has nothing to resume from and reconnects with a
  full snapshot. A token that arrives anyway is ignored rather than honoured:
  pretending to resume would make the client silently skip whatever changed
  while it was away.
- **A listener that falls behind is `RESET`, never silently truncated.** The feed
  buffers a bounded number of events per listener; a listener that exceeds it
  gets `RESET` plus a fresh snapshot, which is exactly what the protocol's
  `RESET` is for.
- **Writes through any surface notify.** The change feed sits *below* the data
  plane, so a Datastore `Commit`, a `fireup local seed`, and every Firestore
  write RPC all reach a Firestore listener — in this store they are the same
  document.
- **Shutting the server down ends its listeners.** A `Listen` stream is
  open-ended, and gRPC graceful shutdown waits for in-flight requests, so the
  server closes its listeners explicitly rather than hanging on Ctrl-C.
- **A half-closed request stream finishes the `Listen` stream.** When a client
  stops writing requests, this server treats that as "done with this stream" and
  completes it — not as "done adding targets, keep streaming". That is the
  narrower of the two legal readings of bidi gRPC, and it is the one the official
  SDKs rely on: `unsubscribe()` in `@google-cloud/firestore` half-closes, drops
  its reference, and never reads the stream again, as do its stream reset and
  watch idle-timeout paths. A server that kept those streams open would leave one
  live session behind per SDK idle cycle, and — because `terminate()` closes the
  HTTP/2 session gracefully, waiting on open streams — a Node process that ever
  called `onSnapshot()` would never exit. Corrected in
  [#81](https://github.com/asakaxgit/fireup/pull/81); until then hyper 0.14 dropped the connection on
  the client's GOAWAY and hid both.

### Transactions

- **Atomic:** every write in a `Commit` applies or none does.
- **Optimistic concurrency:** every document read inside a transaction is
  recorded with its `update_time`. The commit re-checks those in the same store
  transaction as the writes, so a document someone else wrote in the meantime
  fails the commit with `ABORTED` — the status that makes an SDK retry instead
  of losing the update. A document read as *absent* is checked too.
- **No snapshot isolation.** A read inside a transaction sees current state, not
  state as of `BeginTransaction`, so two reads of one document in a transaction
  can differ where production Firestore would repeat the first value. Such a
  transaction cannot *commit* on stale data, so the outcome is a retry rather
  than a wrong write.
- **A query inside a transaction** puts the documents it returned into the read
  set. Documents the query filtered out are not covered, so a concurrent write
  that would have *added* a match does not abort the transaction. Production
  Firestore conflicts on the scanned range.
- **Tokens last 60 seconds**, matching the documented limit, and an expired one
  is `ABORTED`.

### Datastore RPCs (Phase 3)

| RPC | Status | Notes |
|---|---|---|
| `Lookup` | served | Keys map onto Firestore document names; optional property mask (top-level only). |
| `RunQuery` | served | Kind queries with property filters (`=`, `<`, `<=`, `>`, `>=`, `!=`, `IN`, `NOT_IN`), `__key__` filters with the same operators, `AND`, `OR`, order (by `__key__` too), limit, offset, start and end cursors, `HAS_ANCESTOR`, keys-only / property projections / `distinct_on`, kindless ancestor queries (ancestor + all descendant kinds), and named namespaces via `PartitionId.namespace_id`. GQL refused. Nested projection paths stay `UNIMPLEMENTED`. Unbounded kindless (no ancestor) stays `UNIMPLEMENTED`. Property filters are pushed into the store — see [the Datastore pushdown](#the-datastore-surface-pushes-down-too). |
| `Commit` | served | `insert` / `update` / `upsert` / `delete`; incomplete keys allocate numeric ids; transactional and non-transactional; `property_transforms` and `property_mask` (below). |
| `BeginTransaction` / `Rollback` | served | Same optimistic-concurrency model as Firestore. A read-only transaction may be committed when it carries no mutations, as Google's public [read-only transaction sample](https://cloud.google.com/datastore/docs/concepts/transactions) does; with mutations it is `INVALID_ARGUMENT`. (Firestore `Commit` still refuses a read-only transaction.) |
| `AllocateIds` | served | Completes incomplete keys with monotonic numeric ids. |
| `ReserveIds` | served | Acknowledged; local allocations already avoid colliding with completed keys. |
| `RunAggregationQuery` | served | `count()` / `sum()` / `avg()` over a nested structured `Query`. GQL aggregations refused. Nested aggregation property paths stay `UNIMPLEMENTED`. |

Kinds share the Postgres/`MemoryStore` rows with Firestore: `Task/sample` is
`…/documents/Task/sample`. A named Datastore namespace is stored under a
Fireup-private `__ns__/{namespace_id}/` prefix so default-namespace names stay
byte-identical; queries are partition-scoped and do not cross namespaces.
`RunAggregationQuery` serves `count` / `sum` / `avg` over a nested structured
query (filters, limit, offset, and cursors apply; nested projection is cleared
so `sum`/`avg` still see the property). GQL aggregations, nested property
masks, and `HAS_ANCESTOR` inside an `OR` are refused. A kindless query with
`HAS_ANCESTOR` returns the ancestor entity (when present) and every descendant
of any kind; property-value filters and non-`__key__` orders on a kindless
query are `INVALID_ARGUMENT`. Fully unbounded kindless stays refused.
Projection queries (including keys-only and `distinct_on` / `groupBy`) are
served for top-level property names; an entity missing a projected property is
absent from the results.

Property filters compare one value against one value. `!=`, `IN` and `NOT_IN`
are defined from `=`: a property of a different type is "not equal", and an
entity without the property matches none of them. An **array-valued** property
is matched one value at a time, for every operator, as the public queries page
states: `tags = 'y'` matches `['x', 'y']`, and so do `tags != 'x'` and
`tags NOT_IN ['x']`, because `'y'` is a value that is not `'x'`. An empty array
matches nothing. Several range filters (`<`, `<=`, `>`, `>=`) on one property
under `AND` must all hold for **one** value, so `tag > 'learn' AND tag < 'math'`
does not match `['fun', 'programming']`; equality filters do not share that
rule, so `tag = 'fun' AND tag = 'programming'` does. Ordering by an
array-valued property is not the page's "smallest/greatest value" rule yet: it
sorts the array as one value. A filter the proto's "Requires" lists rule out — two
`NOT_EQUAL`/`NOT_IN`, `NOT_IN` beside `IN` or `OR`, an `IN`/`NOT_IN` without a
non-empty array, a `NOT_IN` of more than 10 values, an unset operator — is
`INVALID_ARGUMENT` rather than an empty answer. The "comes first in
`order_by`" requirements are not enforced.

A `__key__` filter compares the entity's key, and a `__key__` order sorts by
it, in the order the public queries page gives keys: path element by path
element, each by kind and then identifier, kinds and names by byte value,
numeric ids numerically, and a numeric id before a name. A key orders before
its own descendants. Every operator a property filter takes works on
`__key__`. Its value must be a complete key in this project and database —
anything else is `INVALID_ARGUMENT`, and a key in a non-default namespace is
`UNIMPLEMENTED`, as everywhere else. One caveat comes from how keys are
stored: a key *name* made only of digits is stored as a document id that reads
back as a numeric id, so it orders among the ids.

A **cursor** is a position in the query's order, with the key breaking every
tie, so a query with no `order` pages in key order. `start_cursor` starts the
answer just after the entity the cursor was taken at, `end_cursor` stops it
just after one, and `offset`/`limit` then apply within that range. Every batch
returns an `end_cursor` — after the last entity returned, else after the last
one skipped, else where the batch started — and never an empty one, because an
empty cursor is how a client asks for the first page. Each result carries its
own cursor, and `skipped_cursor` marks the end of the offset. `more_results` is
`MORE_RESULTS_AFTER_LIMIT` when the limit left entities out,
`MORE_RESULTS_AFTER_CURSOR` when the end cursor did, and `NO_MORE_RESULTS`
otherwise. The cursor carries its entity's key and sort values rather than a
pointer to the entity, so it still resumes after that entity is changed or
deleted. Its bytes are Fireup's own format, not production's; a cursor Fireup
did not write is `INVALID_ARGUMENT`.

#### Datastore property transforms

`Mutation.property_transforms` is the Datastore spelling of the field transforms
above, and it is served with the same four cases and the same refusals:

| `PropertyTransform` | Status |
|---|---|
| `set_to_server_value: REQUEST_TIME` | served |
| `increment` | served |
| `append_missing_elements` | served |
| `remove_all_from_array` | served |
| `maximum` / `minimum` | `UNIMPLEMENTED`, as on the Firestore side |
| A property *path* (`foo.bar`) or an escaped property name | `UNIMPLEMENTED` |

`MutationResult.transform_results` reports what each transform resolved to, in
request order: the timestamp, the new number, or `null` for the array transforms.
A transform on a `delete` mutation is `INVALID_ARGUMENT` — the proto allows them
only on `insert`, `update`, and `upsert`.

A transform names a *property*, and a Datastore property is a document field
under the mapping in [`entity_map.rs`](../../src/local/entity_map.rs), so the
operands cross the same `Value` conversion the entity's own properties do. That
is what makes the result right rather than merely plausible:

- `integer_value` and `double_value` keep their tag, so an integer `increment`
  of an integer property stays exact and the mixed-type rule above applies
  unchanged.
- Array elements convert too, so `remove_all_from_array` of a `key_value`
  matches the reference string the key is stored as, and a `blob_value` matches
  the stored bytes. Comparing the unconverted operand would never match.
- `meaning` and `exclude_from_indexes` on an operand are dropped, as they are
  for every other property Fireup stores — nothing here models indexes.

Property paths are refused rather than guessed at: `foo.bar` names a property
inside an entity value, which is a nested document field, and the Firestore side
refuses nested field paths for the same reason. Datastore escapes `.` and `\` in
a property name, so a name containing either is refused too — incrementing the
wrong property is worse than saying no.

**A transform runs after the operation,** per the proto, and the transforms apply
"regardless of the property mask". Which operation the transform lands on top of
is therefore what decides whether it accumulates:

- *Without* a mask, an `update` or `upsert` replaces the whole entity first, so
  an `increment` accumulates only when the submitted entity carries the
  property's current value — the read-modify-write idiom inside a transaction. A
  mutation that omits the property resets it to the operand. This is the
  Datastore equivalent of `set()` clearing a field before the transform runs,
  noted above.
- *With* a mask that does not name the property, nothing in the write touches it,
  so the transform reads the stored value and the counter climbs across commits
  without the client ever sending it. `property_mask: {paths: ["title"]}` plus
  `increment("hits", 1)` is the useful shape, and the same pairing as Firestore's
  `update_mask` + `update_transforms`.

#### Datastore `property_mask` on a mutation

`Mutation.property_mask` restricts an `insert`/`update`/`upsert` to the
properties it names, mapped onto the shared store's masked-write primitive:

| Mask shape | Behaviour |
|---|---|
| A path the entity carries | Written, as an unmasked write would |
| A path the entity omits | **Deleted**, per the proto |
| A property the mask does not name | Left untouched, even if the entity carries a value for it |
| `__key__` | Accepted and ignored — the key travels in the entity's key, so it names no field |
| A property *path* (`foo.bar`) or an escaped name | `UNIMPLEMENTED`, as for a transform's property and the Firestore `update_mask` |
| An empty path | `INVALID_ARGUMENT` — "a path must not be empty" |
| Any other reserved (`__`-wrapped) name | `INVALID_ARGUMENT` |

A mask does not weaken the operation's own precondition: a masked `insert` on an
existing entity is still `ALREADY_EXISTS` and a masked `update` on a missing one
is still `NOT_FOUND`. On a `delete` the mask is ignored, per the proto, so the
whole entity is removed rather than some of its properties.

### Other known limits

- **A query is decided in the server process, not in SQL.** Filtering,
  ordering, cursors, and limiting all happen in Rust, so both stores answer a
  query identically ([`src/local/query.rs`](../../src/local/query.rs) explains
  the trade-off). The Postgres store narrows *what it reads* first — see
  [Query pushdown](#query-pushdown-postgres-only) — but the answer is always the
  in-process one, and a cursor still narrows only the result set and never the
  scan. The in-memory store reads the whole collection every time, and a
  collection group query reads every matching collection below its parent.
  Either way this is a local-development engine, not a production query planner:
  there is no cost model, no index selection, and no `EXPLAIN`.
- **Nested mask paths are refused on both surfaces.** A Firestore `update_mask`
  or a Datastore `property_mask` naming `foo.bar` is `UNIMPLEMENTED` rather than
  overwriting the whole parent field; top-level paths are served, including the
  field deletion a masked path with no submitted value means.
- **No point-in-time reads.** The store keeps only the current version of a
  document, so any `read_time` consistency selector is refused rather than
  answered with current data.
- **No indexes and no index errors.** Production Firestore rejects some queries
  until a composite index exists; Fireup runs them. A query that works here can
  still need an index in production.
- **Rules only where they are loaded.** A project without Security Rules is
  open: every request is served, and an ID token from the auth service is not
  required. A project with rules is checked — see
  [Security Rules](#security-rules) — but the tokens are unsigned, so rules
  separate callers in a test suite, not attackers. Bind loopback only (the
  default).
- **In-memory unless `--postgres-url` is given**, in which case data survives a
  restart.

## Security Rules

Cloud Firestore Security Rules are **loaded per project and enforced** on the
Firestore surface: a request to a project with rules is served only where an
`allow` statement permits it, and answered `PERMISSION_DENIED` otherwise. The
Datastore surface does not consult rules, as in production, where Datastore
access is governed by IAM.

| How | What it does |
|---|---|
| `--rules-file PATH` | Load a rules file for `--project-id` at startup. A file that cannot be read, is empty, or does not parse stops startup. |
| `PUT /emulator/v1/projects/{p}:securityRules` | Replace project `p`'s rules. The body is `{"rules":{"files":[{"content":"<text>"}]}}`, which is what `@firebase/rules-unit-testing`'s `loadFirestoreRules` (and so `initializeTestEnvironment({ firestore: { rules } })`) sends. |
| `GET /emulator/v1/projects/{p}:securityRules` | Fireup-local, for debugging: the loaded rules, in the shape `PUT` accepts, or `"rules": null`. |

```sh
curl -X PUT http://127.0.0.1:4589/emulator/v1/projects/demo:securityRules \
  -d '{"rules":{"files":[{"content":"rules_version = '"'"'2'"'"';\nservice cloud.firestore {}"}]}}'
# -> {"enforced": true, "files": 1, "projectId": "demo", "sourceBytes": 47}
```

### Loading

- **Rules are per project.** The Firestore surface answers for any project id
  in a document name, so loading rules for `demo-a` leaves `demo-b` open.
- **No rules loaded means open** — every request is served — which is the
  documented behaviour of a local Firestore with no rules file. When some other
  project does have rules, the first request to an open one logs a warning: a
  mistyped project id would otherwise leave a test suite passing against an
  unprotected database.
- **A load replaces**, never merges. A refused load (no body, not JSON, no
  `rules.files`, an empty file, more than one file, a file that does not parse)
  is a `400` and leaves the previous rules in place.
- **The source is parsed at load**, conditions and function bodies included,
  and a file that does not parse is refused with its line and column —
  `rules.files[0]:3:11: unknown method \`reed\`; ...` — rather than loaded as
  no rules. What is read: `rules_version` (`'1'`, the default, or `'2'`), one
  `service cloud.firestore` block, nested `match` blocks, `allow` with `get`,
  `list`, `read`, `create`, `update`, `delete` and `write`, and `function`
  declarations with `let` bindings and a `return`. Anything else — another
  service, an `allow` outside a `match`, an unknown statement, method, escape or
  type name — is refused rather than skipped.
- **`match` paths** follow the public rules structure page: `{name}` matches
  one segment, `{name=**}` matches zero or more under `rules_version = '2'`
  (one or more, and only at the end of the path, under `'1'`), nested blocks
  join their paths, and a block applies only to documents its whole path
  matches. Fireup-local restrictions, refused at load because no public
  source defines them: at most one `{name=**}` on a path, counting enclosing
  blocks; no wildcard name reused on the same path; `match` nesting at most
  100 deep; an expression at most 100 levels deep, with brackets, calls and
  unary operators nested at most 32 deep. Only one file per ruleset is read.

### Who is calling

`request.auth` is read from each gRPC request's `authorization` metadata
([`src/local/rules/request_auth.rs`](../../src/local/rules/request_auth.rs)),
for the project named in the request's own resource name — never the server's
`--project-id` — so a token minted for one project is not accepted for another.

| Credential | Caller |
|---|---|
| none | signed out: `request.auth == null` |
| `Bearer <ID token>` | the user the token names: `request.auth.uid`, and every claim as `request.auth.token` |
| `Bearer owner` **from a loopback address** | a server client library (Admin SDK, `withSecurityRulesDisabled`): bypasses rules, as server client libraries do in production |
| `Bearer owner` from anywhere else | `UNAUTHENTICATED` |
| anything unreadable | `UNAUTHENTICATED`, not "signed out" |

- **An ID token's** audience, issuer (when present) and subject are checked; a
  token whose `sub` and `user_id` name different users is refused. **Expiry is
  not checked**: the `authenticatedContext` tokens `@firebase/rules-unit-testing`
  builds carry an `exp` of an hour after an `iat` of 0, and since nothing signs
  these tokens anyone could mint one that has not expired, so the check would
  protect nothing and refuse every rules test.
- **`Bearer owner` is a constant** anyone can send, which is why it is honoured
  only from loopback. `fireup shadow` forwards a client's `authorization` as it
  arrived, from the proxy's own loopback connection, so a client of a shadow
  bound to a non-loopback address can bypass the shadow copy's rules. The
  shadow only ever answers with the primary's response.
- **The loopback check does not cover the rules themselves.** The `PUT
  :securityRules` endpoint takes any peer, as it must for a server published
  from a container, so on a non-loopback bind a caller refused `Bearer owner`
  can replace the rules with `allow read, write: if true` instead.
- Credentials are not read at all for a project with no rules.

### What is enforced

| Request | Checked as |
|---|---|
| `GetDocument`, `BatchGetDocuments` | `get` per document, with `resource` `null` for one that does not exist. One denied document fails the call. |
| `RunQuery`, `ListDocuments` | `list` per document returned, before any `select` or mask. One denied document fails the query: rules are not filters. |
| `Listen` | per target: `get` per document of a documents target, `list` per document of a query target, on the first snapshot and on every change. A denied target is removed with `PERMISSION_DENIED` as its cause; the stream's other targets carry on. |
| `CreateDocument`, `UpdateDocument`, `DeleteDocument`, `Commit` | `create`, `update` or `delete` per write — `create` when the document does not exist, `update` when it does — all checked before any is applied. One denied write fails the commit with nothing written. |
| `BatchWrite` | each write on its own; a denied write fails only its own slot. |
| `ListCollectionIds` | no rule method applies, so only a server client library is served. |
| `BeginTransaction`, `Rollback` | no document, nothing to check. |

- **Default deny.** A request no `allow` statement covers is denied, as is one
  whose every condition is `false`, not a bool, or an error.
- **`request.resource`** is the document exactly as the write will leave it —
  a merge over the stored fields, with `serverTimestamp()`, `increment()` and
  the array transforms applied — computed by the same code the commit runs.
  `request.time` is the commit time at the millisecond precision
  `serverTimestamp()` resolves to, so
  `request.resource.data.createdAt == request.time` holds for one.
- **A checked write is pinned** to the document state it was checked against:
  if another write changes that document before the commit lands, the commit
  aborts (`ABORTED`) rather than applying a write the rules never saw.
- **One request, one database.** A batch naming documents in more than one
  database is `INVALID_ARGUMENT`, since it could not be checked against one
  set of rules.
- A denial says why, after the standard
  `Missing or insufficient permissions.` — the method, the path, and the
  condition that failed — to make a failing rules test quick to read.

### Expression support

| | Served |
|---|---|
| **Variables** | `request.auth` (`.uid`, `.token.*`), `request.resource` (`.data`, `.id`, `.__name__`), `request.time`, `request.method`, `request.path`, `resource` (same shape as `request.resource`), every `match` wildcard |
| **Literals** | `null`, `true`/`false`, ints, floats, `'strings'`/`"strings"`, `[lists]`, `{'maps': ...}`, paths such as `/databases/$(database)/documents/users/$(request.auth.uid)` |
| **Operators** | `.` `[]` `!` unary `-` `*` `/` `%` `+` `-` `<` `<=` `>` `>=` `==` `!=` `in` `is` `&&` `\|\|` `? :`, with `error && false` = `false` and `error \|\| true` = `true` |
| **Functions** | `function` with parameters, `let` and `return`, called up to 20 deep; `get()` and `exists()` on documents of the request's own database, at most 10 documents per single-document request and 20 per multi-document one; `int()`, `float()`, `string()`, `path()`, `debug()` |
| **Methods** | string `size` `lower` `upper` `trim`; list `size` `hasAll` `hasAny` `hasOnly` `concat`; map `size` `keys` `values` `get(key, default)`; bytes `size` |

Deferred — each evaluates to an error, and so denies, rather than to a guess:

- `request.query` (`limit`, `offset`, `orderBy`). A query is checked document
  by document instead of being proved safe from its constraints, so a query
  production would refuse because it *could* return a denied document is
  served here as long as it *does* not.
- `getAfter()` and `existsAfter()`.
- Map `diff()` and `affectedKeys()`, string `matches()`, `split()` and
  `replace()`, list `toSet()`, `join()` and `removeAll()`, sets.
- `timestamp` and `duration` methods and arithmetic, `math.*`, `hashing.*`,
  `latlng.*`. Timestamps compare with `<` `==` and friends.
- A `function` declared directly in the `service` block cannot see `match`
  wildcards; one declared in a `match` block sees every wildcard on the path
  it is evaluated for, including those of nested blocks below its own.
- `get()` and `exists()` see the database as it was before the request; a
  write earlier in the same batch is not visible to them.
- A transaction's reads are checked when they are made; its commit's writes
  are checked like any other commit.
- A `Listen` target keeps the rules its project had when the target was added.
  A target opened before rules are loaded stays open, and one opened before a
  replacement keeps the old rules. Load rules before opening listeners.

### Testing with `@firebase/rules-unit-testing`

Google's open-source rules unit-testing library works against `fireup local`
unchanged, with two departures from its docs.
[`scripts/smoke-local-rules.sh`](../../scripts/smoke-local-rules.sh) runs
[`tests/local-smoke-rules/smoke.mjs`](../../tests/local-smoke-rules/smoke.mjs)
on every pull request, in the `security rules (rules-unit-testing)` CI job;
read it for a complete example.

```js
import { readFileSync } from 'node:fs'
import { assertFails, assertSucceeds, initializeTestEnvironment } from '@firebase/rules-unit-testing'
import { doc, getDoc, runTransaction } from 'firebase/firestore'

const env = await initializeTestEnvironment({
  projectId: 'demo-my-app',
  firestore: { host: '127.0.0.1', port: 4589, rules: readFileSync('firestore.rules', 'utf8') },
})
const alice = env.authenticatedContext('alice').firestore()

await assertSucceeds(getDoc(doc(alice, 'users/alice')))
await assertFails(runTransaction(alice, async (tx) => tx.set(doc(alice, 'users/bob'), { name: 'x' })))
```

| Library call | Against `fireup local` |
|---|---|
| `initializeTestEnvironment({ firestore: { host, port, rules } })` | served — loads the rules; a file that does not parse rejects with its line and column |
| `authenticatedContext(uid, claims)`, `unauthenticatedContext()` | served — `request.auth.uid`, and the claims as `request.auth.token` |
| `withSecurityRulesDisabled(fn)` | served — the context sends `Bearer owner`, honoured from loopback |
| `assertSucceeds`, `assertFails` | served — a denial is `PERMISSION_DENIED`, which is what `assertFails` looks for |
| `getDoc`, `getDocs`, `onSnapshot`, `runTransaction` | served, and checked as [above](#what-is-enforced) |
| `setDoc`, `addDoc`, `updateDoc`, `deleteDoc`, `writeBatch` | **hang** — the web SDK sends them over the streaming `Write` RPC, which is `UNIMPLEMENTED` here, and retries that forever instead of failing. Write with `runTransaction` until `Write` is served |
| `clearFirestore()` | **not served** — its `DELETE /emulator/v1/projects/{p}/databases/(default)/documents` is a `404`. Use a project id per test file or run instead |
| `FIREBASE_EMULATOR_HUB` discovery, `firebase emulators:exec` | not served — pass `host` and `port`, or set `FIRESTORE_EMULATOR_HOST` |
| `database`, `storage` options, `clearDatabase()`, `clearStorage()` | not served — Fireup has no Realtime Database or Cloud Storage |

Rules features the smoke proves, each through the library: `get` vs `list`,
`create` vs `update` vs `delete`, `request.resource.data` validation with
`keys().hasOnly()`, `is`, `size()`, comparing `request.resource` with
`resource`, a transaction denied as a whole, a query refused when one result is
denied, `serverTimestamp()` equal to `request.time`, custom claims, `exists()`,
`function` with parameters, and a listener removed with `permission-denied`.
The last check asserts a gap: a rule that reads `request.query` denies.

### Not covered

- **Language features listed under [Deferred](#expression-support)** —
  `request.query`, `getAfter()`/`existsAfter()`, map `diff()`, string
  `matches()`/`split()`/`replace()`, sets, `timestamp`/`duration` methods,
  `math.*`, `hashing.*`, `latlng.*`. Each denies rather than guesses.
- **The Emulator Suite's tooling around rules** — no rules playground,
  evaluation trace or coverage report, and no `firebase.json` / `firestore.rules`
  discovery: load the file with `--rules-file` or `initializeTestEnvironment`.
- **More than one file per ruleset**, and rules for any service but
  `cloud.firestore`.
- **Datastore** — no rules, as in production.
- **The HTTP surface** does not check `Host`, so a page loaded from another
  origin could reach the unauthenticated control endpoints (`:securityRules`,
  the auth emulator's admin paths) through DNS rebinding. Bind loopback only,
  and do not browse untrusted sites with a server running, until it does.

## Firebase Auth / Identity Platform

> **Local development only.** The ID tokens this serves are **unsigned**, no API
> key or admin credential is checked, and passwords are hashed without a work
> factor. Anything that can reach the port can act as any account. The default
> bind is loopback; keep it that way, and never point anything holding real
> credentials at it.

```bash
export FIREBASE_AUTH_EMULATOR_HOST=127.0.0.1:4589
```

Official SDKs read that variable and address Identity Toolkit with the API host
as the first path segment, so the live routes are
`/identitytoolkit.googleapis.com/v1/accounts:signUp` and friends. The bare
`/v1/...` form is accepted too, which is what makes the `curl` examples below
work.

### What is served

| Endpoint | Purpose |
|---|---|
| `POST /v1/accounts:signUp` | email+password sign-up; **anonymous** sign-in when neither is given |
| `POST /v1/accounts:signInWithPassword` | password sign-in |
| `POST /v1/accounts:signInWithCustomToken` | sign in with an Admin SDK custom token; creates the uid if new |
| `POST /v1/accounts:lookup` | read the signed-in account (`idToken`) |
| `POST /v1/accounts:update` | change own profile, email, or password; **or** apply an email action code |
| `POST /v1/accounts:delete` | delete own account |
| `POST /v1/accounts:sendOobCode` | request a password-reset, verification, or sign-in link |
| `POST /v1/accounts:resetPassword` | check a reset code, and confirm it with a new password |
| `POST /v1/accounts:signInWithEmailLink` | passwordless sign-in; creates the account if it is new |
| `POST /v1/token` | exchange a refresh token for a new ID token (`securetoken` host) |
| `POST /v1/projects/{p}/accounts` | admin: create an account, optionally with a chosen uid and claims |
| `POST /v1/projects/{p}/accounts:lookup` | admin: read accounts by uid or email |
| `POST /v1/projects/{p}/accounts:update` | admin: change any account, including `disableUser` and `customAttributes` |
| `POST /v1/projects/{p}/accounts:delete` | admin: delete an account |
| `POST /v1/projects/{p}/accounts:sendOobCode` | admin: generate a link, with `returnOobLink` |
| `GET /v1/projects/{p}/accounts:batchGet` | admin: list accounts, paged by `maxResults`/`nextPageToken` |
| `GET /emulator/v1/projects/{p}/config` | the local config an SDK may probe |
| `GET /emulator/v1/projects/{p}/oobCodes` | read pending email links — the stand-in for a mailbox |
| `DELETE /emulator/v1/projects/{p}/oobCodes` | drop pending links, leaving accounts alone |
| `DELETE /emulator/v1/projects/{p}/accounts` | clear every account **and** every pending link |
| `GET /emulator/action` | where a generated link points (Fireup's own route, not a Google page) |

Verified against the official SDKs, not just against our own idea of the
contract: `scripts/smoke-local-auth.sh` drives this surface with
`firebase-admin` and the `firebase` client SDK over
`FIREBASE_AUTH_EMULATOR_HOST`. In Admin SDK terms, that covers `createUser`,
`getUser`, `getUserByEmail`, `updateUser`, `setCustomUserClaims`, `listUsers`
(paged), `deleteUser`, `createCustomToken`, `verifyIdToken`,
`generatePasswordResetLink`, and `generateEmailVerificationLink`; and on the
client, `signInWithEmailAndPassword`, `signInWithCustomToken`,
`signInAnonymously`, token refresh, `sendPasswordResetEmail`,
`verifyPasswordResetCode`, `confirmPasswordReset`, `sendEmailVerification`,
`applyActionCode`, `sendSignInLinkToEmail`, `isSignInWithEmailLink`,
`signInWithEmailLink`, `verifyBeforeUpdateEmail`, and `deleteUser`. It also
calls each `/emulator/` control endpoint above directly and follows a minted
link to `/emulator/action`, the way a developer would. See [Tests](#tests).

That smoke test is worth its upkeep: it caught a bug Fireup's own tests could
not. The client SDK's email-link parser requires an `apiKey` parameter in the
link and returns nothing without one, so a link built without it made
`isSignInWithEmailLink` quietly answer `false` — while every Rust test, written
from the same reading of the published link format, passed.

```bash
# Sign up, then sign in.
curl -s localhost:4589/v1/accounts:signUp \
  -H 'content-type: application/json' \
  -d '{"email":"ada@example.com","password":"secret12","returnSecureToken":true}'

curl -s localhost:4589/v1/accounts:signInWithPassword \
  -H 'content-type: application/json' \
  -d '{"email":"ada@example.com","password":"secret12"}'

# Admin: create a user with a chosen uid and a custom claim.
curl -s localhost:4589/v1/projects/fireup-local/accounts \
  -H 'content-type: application/json' \
  -d '{"localId":"u1","email":"u1@example.com","password":"secret12","customAttributes":"{\"role\":\"editor\"}"}'

# Admin: list users, and wipe them between test runs.
curl -s 'localhost:4589/v1/projects/fireup-local/accounts:batchGet?maxResults=50'
curl -s -X DELETE localhost:4589/emulator/v1/projects/fireup-local/accounts
```

### Email flows: no mail is sent, and the link is readable

Password reset, email verification, and email-link sign-in all work the same
way in Identity Toolkit: a client asks for an action, the service mints a
single-use **oobCode** and mails the user a link carrying it, and the click
comes back as a second call that redeems the code.

`fireup local` mints real codes and builds real links, but **sends no email**,
and will not: an SMTP client in a local development tool is a credential to
configure, a port to open, and a way to accidentally mail a real person from a
test suite. The link goes nowhere outbound. Instead it is

- **logged at `info`** by the request that minted it, so it is sitting in the
  terminal the server runs in, and
- **readable at `GET /emulator/v1/projects/{p}/oobCodes`**, which is the
  documented local-only control endpoint for exactly this.

That endpoint is the mailbox. Reading it is the intended way a test or a
developer follows one of these flows, not a workaround:

```bash
# 1. The app asks for a reset. The response says only which address it went to.
curl -s localhost:4589/v1/accounts:sendOobCode \
  -H 'content-type: application/json' \
  -d '{"requestType":"PASSWORD_RESET","email":"ada@example.com"}'
# -> {"kind":"identitytoolkit#GetOobConfirmationCodeResponse","email":"ada@example.com"}

# 2. Read the link the user would have been mailed.
curl -s localhost:4589/emulator/v1/projects/fireup-local/oobCodes
# -> {"oobCodes":[{"email":"ada@example.com","requestType":"PASSWORD_RESET",
#                 "oobCode":"...","oobLink":"http://127.0.0.1:4589/emulator/action?mode=resetPassword&oobCode=...&apiKey=...&lang=en"}]}

# 3. Finish it with the code.
curl -s localhost:4589/v1/accounts:resetPassword \
  -H 'content-type: application/json' \
  -d '{"oobCode":"<the code>","newPassword":"a-new-password"}'
```

Which call redeems which code:

| `requestType` | Asked for by | Redeemed by | SDK calls |
|---|---|---|---|
| `PASSWORD_RESET` | `email` | `accounts:resetPassword` | `sendPasswordResetEmail` → `verifyPasswordResetCode` / `confirmPasswordReset` |
| `VERIFY_EMAIL` | `idToken` (admin: `email`) | `accounts:update` with `oobCode` | `sendEmailVerification` → `applyActionCode` |
| `EMAIL_SIGNIN` | `email` | `accounts:signInWithEmailLink` | `sendSignInLinkToEmail` → `signInWithEmailLink` |
| `VERIFY_AND_CHANGE_EMAIL` | `idToken` + `newEmail` (admin: `email` + `newEmail`) | `accounts:update` with `oobCode` | `verifyBeforeUpdateEmail` → `applyActionCode` |

The rules these follow:

- **A code is single-use.** Redeeming it deletes it; a second attempt is
  `INVALID_OOB_CODE`. A redemption that *failed* (a weak password, a taken
  address) leaves the code usable, so a rejected form can be resubmitted.
- **A code expires after an hour**, the published default lifetime of a reset
  link. Past that it is `EXPIRED_OOB_CODE` — a different answer from
  `INVALID_OOB_CODE` on purpose, because "ask for a new link" and "that code is
  wrong" are different instructions. Expired codes drop out of the listing.
- **Codes are durable** with `--postgres-url`, in their own
  `fireup_local_auth_oob_codes` table. A link survives a server restart, which
  is what happens when a developer recompiles mid-flow.
- **Completing a reset or an email change revokes outstanding sessions** —
  `validSince` moves, and old refresh tokens stop working. Merely *verifying* an
  address does not, or every app would sign its user out the moment they
  verified.
- **A sign-in link checks the address it was issued for.** `signInWithEmailLink`
  requires the `email` too, so a forwarded link does not sign in whoever
  received it.
- **Only the admin endpoint hands back the link.** `returnOobLink` on
  `POST /v1/projects/{p}/accounts:sendOobCode` is how the Admin SDK's
  `generate*Link` methods work. A client asking for it is ignored: a reset link
  for any address is exactly what an attacker would want.
- **`GET /emulator/action` is Fireup's own route**, not a Google page and not
  part of the Identity Toolkit API. It exists so a generated link resolves to
  something instead of a 404. Following a verification link applies it — which
  is what clicking one does — while a reset or sign-in link reports the pending
  action and the call that finishes it, and stays redeemable.

### Non-goals

These answer `501` with a message naming the gap, not a vague `404`:

- **Phone auth** — `sendVerificationCode`, `signInWithPhoneNumber`, and
  `sendOobCode` with `requestType: PHONE_VERIFICATION`.
- **Multi-factor enrolment and tenants** — the whole Identity Platform `v2`
  surface.
- **Federated / OAuth providers** — `signInWithIdp`, `createAuthUri`.
- **Batch account writes** — `accounts:batchDelete` and `accounts:batchCreate`,
  so the Admin SDK's `deleteUsers()` and `importUsers()` are refused. Delete and
  create one at a time instead. Not a hard problem, just not done; the refusal
  names the gap and leaves every account untouched.
- **Session cookies** — `createSessionCookie` / `verifySessionCookie`. These are
  a separate token format from ID tokens, and nothing here needs them yet.
- **Production key material.** Nothing generates or ships a signing key.
- **Sending email.** See above — the codes are real, the delivery is not.

`scripts/smoke-local-auth.sh` asserts that the phone, `v2`, federated,
batch-write, and session-cookie gaps *fail cleanly* — `501` with a message
naming the gap, a mapped SDK error where an SDK call reaches them, and no
account or code created on the way out — so a gap stays a gap rather than
becoming a surprise. If
one of them is implemented later, that check fails and says so. The
out-of-band gap used to be in that list; it is now a set of real assertions
above it, which is what that check is for.

### Tokens

ID tokens are JWTs with header `{"alg":"none","typ":"JWT"}`, the **published**
claim set (`iss`, `aud`, `sub`, `user_id`, `auth_time`, `iat`, `exp`, `email`,
`email_verified`, `firebase.identities`, `firebase.sign_in_provider`, plus custom
claims at the top level), and an empty signature. That is the shape official
open-source SDKs accept when `FIREBASE_AUTH_EMULATOR_HOST` is set: they verify
claims and skip the signature.

A local server has no Google private key, and inventing one would mean shipping
production-shaped key material — a non-goal. So tokens are unsigned, and the
trust boundary is the loopback bind.

Refresh tokens are **Fireup's own** opaque encoding (clients treat them as
opaque by contract, so there is nothing to imitate). Revocation works through
`validSince`: changing an email or password, or an admin setting `validSince`,
invalidates refresh tokens issued earlier, and `/v1/token` then answers
`TOKEN_EXPIRED`.

#### Session claims vs account claims

Two things that look alike are deliberately kept apart:

- **Account claims** — what `setCustomUserClaims` (`accounts:update`) stores on
  the account. They appear in every ID token the account gets, and only an admin
  call changes them.
- **Session claims** — the `claims` an Admin SDK puts in a custom token via
  `createCustomToken(uid, claims)`. They apply to the session that token opens,
  layered over the account's claims, and are **not** written to the account.

So signing in with a custom token does not edit the account, and
`firebase.sign_in_provider` reports how *that session* authenticated (`custom`)
rather than how the account was originally created. Both facts ride on the
refresh token, so a refresh re-issues the same session instead of silently
weakening it an hour in.

### Accounts are not documents

Accounts live in their own store, never as Firestore documents. Keeping them in
the document store would put them in `GET /health`'s document count, in a
`fireup local seed`, and — worst — make them readable and writable through the
Firestore API by any client that guessed the path. `tests/local_auth_tests.rs`
asserts that signing a user up leaves the document count at zero.

Passwords are stored as a per-account salt and a single SHA-256 digest. That is
**not** a password-storage scheme for anything real — no work factor, so it does
not resist offline guessing. It exists so a shared dev database is not full of
plaintext passwords.

### How accounts are stored in PostgreSQL

One row per account in `fireup_local_auth_users`, created on startup under its
own advisory lock:

| Constraint | Why |
|---|---|
| `PRIMARY KEY (project_id, local_id)` | A uid is unique within a project, and the same uid may exist in two projects. |
| `UNIQUE (project_id, email) WHERE email IS NOT NULL` | One account per email, while any number of **anonymous** accounts share a null email. A non-partial index would break the second anonymous sign-in. |

Both constraints are enforced by the database rather than by a read-then-write,
which two concurrent sign-ups could both win. `EMAIL_EXISTS` and
`DUPLICATE_LOCAL_ID` are the constraint violations translated back into the codes
SDKs match on.

Timestamps are epoch-millisecond `bigint`s, because they are echoed back to
clients verbatim and a round trip through a type with different precision would
change them.

The frozen v1 RPC surface — what has to land before we call this
"SDK-compatible CRUD + simple query" — is the `firestore-v1-contract` document on
[#45](https://github.com/asakaxgit/fireup/pull/45).

## Layout

```
src/local/
  mod.rs             server wiring: protocol multiplexing, spawn(), serve()
  config.rs          LocalConfig and the Service enum
  names.rs           resource-name parsing (projects/*/databases/*/documents/**)
  store.rs           the Store trait, MemoryStore, and the conformance suite
  postgres_store.rs  the durable Store implementation
  postgres_filter.rs Firestore filter → SQL WHERE fragment, for pushdown
  query.rs           StructuredQuery compilation and evaluation
  transactions.rs    transaction tokens, read sets, and the conflict check
  value_json.rs      Firestore Value ⇄ JSON, the format of data at rest
  entity_map.rs      Datastore Key/Entity ⇄ Firestore document mapping
  datastore_filter.rs Datastore Filter → compiled Predicate, for pushdown
  http.rs            the HTTP/1.1 surface: GET /, GET /health, and auth routing
  seed.rs            export → store
  firestore.rs       the google.firestore.v1.Firestore service implementation
  datastore.rs       the google.datastore.v1.Datastore service implementation
  auth/
    mod.rs             what the auth surface serves, and what it deliberately does not
    api.rs             the Identity Toolkit REST handlers (no socket work)
    token.rs           ID / custom / refresh tokens
    user.rs            the AuthUser record and password hashing
    store.rs           the UserStore trait, MemoryUserStore, and its conformance suite
    postgres_store.rs  the durable UserStore implementation
```

`MemoryStore` uses a `BTreeMap` rather than a hash map because every query shape
Firestore needs (list a collection, scan a subtree) is a key-prefix range scan,
already in the order Firestore sorts `__name__` in.

Writes all funnel through one method, `Store::commit`, which applies a batch
atomically and checks each write's precondition inside the same store
transaction. `CreateDocument`, `UpdateDocument`, `DeleteDocument`, `Commit`, and
`BatchWrite` are all callers of it, so there is no RPC with its own idea of what
a precondition means — and no check-then-write pair for a concurrent writer to
slip into.

### How documents are stored in PostgreSQL

One row per document in `fireup_local_documents`, created on startup (under an
advisory lock, because `CREATE TABLE IF NOT EXISTS` is not race-safe):

| Column | Why |
|---|---|
| `name` | Primary key: the full Firestore resource name. |
| `project_id`, `database_id`, `parent`, `collection_id`, `document_id` | What collection reads and queries filter and order on. Deriving them from `name` at query time would mean no index could help. |
| `fields` (`jsonb`) | The document's fields in the public Firestore REST value shape: `{"rank": {"integerValue": "7"}}`. Legible to SQL, which is what makes [query pushdown](#query-pushdown-postgres-only) possible. |
| `create_time_seconds` / `_nanos`, `update_time_seconds` / `_nanos` | Exact. `timestamptz` only keeps microseconds, and clients compare `update_time` exactly — it is a write precondition — so rounding it would break a precondition that should succeed. |

Two indexes come with it: a btree on `(parent, collection_id, document_id)`,
which *is* the collection read, and a GIN index on `fields`, which serves the
pushed-down equality and field-presence filters.

The table is created in the connection's default schema, so a role whose
`search_path` changes between runs would look at a different table.

`src/local/value_json.rs` owns that encoding; its tests round-trip every value
type an SDK can store, including `int64` past 2^53 (written as a string),
non-finite doubles, raw bytes, and nested maps and arrays.

A timestamp is written as RFC 3339 with nanosecond precision and a `Z`, which
is a fixed 30 bytes — the property the
[pushdown](#query-pushdown-postgres-only) relies on to compare timestamps as
text. That holds only for years 0001–9999, which is the range both
`google.protobuf.Timestamp` and Firestore are specified for, so a timestamp
outside it is refused with `INVALID_ARGUMENT` at the **write**, by both stores.
Rows a build before that check wrote — the year appears signed and five digits
wide, `+11476-…` — are still read back exactly, and are kept out of the text
comparison rather than compared wrongly.

## Protos

The `.proto` files under `proto/google/` are vendored from the public
[googleapis](https://github.com/googleapis/googleapis) repo (Apache-2.0) at a
pinned commit. Refresh or bump them with:

```bash
scripts/vendor-googleapis-protos.sh                   # refresh at the current pin
GOOGLEAPIS_COMMIT=<sha> scripts/vendor-googleapis-protos.sh   # bump the pin
```

The script resolves imports transitively, so adding a root to its `ROOTS` list
pulls whatever that root needs. `build.rs` compiles messages with `prost-build`
and the Firestore service stubs with `tonic-build`.

**If you bump the pin, update `docs/licenses/FIREBASE_GCP_LOCAL.md`.** That is a
project rule, not a preference.

## Tests

Three layers, because they prove different things:

```bash
# Fast: drives the server over real gRPC and real HTTP/1.1.
cargo test --test local_firestore_tests
cargo test --test local_datastore_tests
cargo test --test local_auth_tests
cargo test --lib local::

# Faster still, and needs no server: the matrix above and the suite that
# checks it have to agree.
cargo test --test fidelity_matrix_tests

# Durable stores. Skip unless a dedicated test database is configured.
FIREUP_TEST_POSTGRES_URL=postgresql://fireup:pw@127.0.0.1:5433/fireup_dev \
  cargo test --test local_postgres_store_tests --test local_auth_postgres_tests

# Slow but conclusive: every row of the fidelity matrix, driven by Google's
# official client libraries. One command for all three layers below.
scripts/conformance-local.sh

# Or the individual smoke scripts, which are narrower and quicker to read.
scripts/smoke-local-firestore.sh
scripts/smoke-local-datastore.sh
scripts/smoke-local-auth.sh
scripts/smoke-local-rules.sh

# The merge gate: every smoke suite on both stores, against the committed
# baseline. See "Fidelity regression gate" below.
FIREUP_SMOKE_POSTGRES_URL=... scripts/fidelity-smoke-gate.sh
```

Each smoke script builds the binary, starts the server on a free port, runs its
Node test, and stops the server. They need network access the first time, to
`npm install` into `tests/local-smoke/` (Firestore and Auth),
`tests/local-smoke-datastore/` and `tests/local-smoke-rules/` (Security Rules,
which needs Node 24.12 or later).

### The conformance suite

The fidelity matrix above is the promise `fireup local` makes about itself, and
`tests/conformance/` is what keeps it honest. The matrix is mirrored as data in
[`tests/conformance/matrix.json`](../../tests/conformance/matrix.json) — one
entry per documented row, each with the status it claims — and the suite runs
one probe per entry:

| Status in the matrix | What the probe has to prove |
|---|---|
| `served` | the feature works through an official SDK |
| `unimplemented` | the call fails with gRPC `UNIMPLEMENTED` **and** a message naming the gap |
| `documented-divergence` | the documented, deliberately-different behaviour still holds |

The matrix decides which of those a row demands, so **flipping a row flips what
CI requires**. A probe with no branch for the status its row claims is a
failure, not a skip: you cannot mark something served without writing the check
that proves it. Coverage is enforced in both directions too — a documented row
with no probe fails, and a probe for a row that no longer exists fails.

`cargo test --test fidelity_matrix_tests` is the cheap half of that. It parses
the tables in this file, compares them with `matrix.json` row by row, checks
every RPC in the vendored protos has a documented status, and checks every
entry is claimed by a probe. No server, no network, under a second — so drift
is caught long before anyone waits on an SDK.

Three drivers run the probes, because a client library only exercises the RPCs
it chooses:

- **`node-sdk`** — `@google-cloud/firestore` and `@google-cloud/datastore`.
- **`node-grpc`** — raw gRPC over the vendored public protos, for what no SDK
  will send: `GetDocument` (a `.get()` goes to `BatchGetDocuments`),
  `CreateDocument`/`UpdateDocument`/`DeleteDocument` (all of which go through
  `Commit`), `PartitionQuery`, `ExecutePipeline`, the streaming `Write`,
  `Listen` (see below), `ReserveIds`, Datastore GQL, cursors, property masks and
  property transforms, a `read_time` consistency selector, a `find_nearest`
  clause, a `maximum`/`minimum` field transform, a collection group query with
  no collection id, and a literal `== NaN`.
- **`auth-smoke`** — the Identity Toolkit rows, driven by `firebase-admin` and
  the `firebase` client SDK in `scripts/smoke-local-auth.sh`.

`tests/conformance/python/conformance.py` then re-runs the subset marked
`"python": true` with Google's official **Python** libraries. Two SDKs do not
agree about which RPC implements which call or how a status maps to an
exception — the Python library reports `UNIMPLEMENTED` as
`MethodNotImplemented`, for one — so a server that satisfies one can still fail
the other. It is optional: `scripts/conformance-local.sh` skips it with a
message when `google-cloud-firestore` is not installed, and never counts a
missing dependency as a pass.

```bash
python3 -m pip install -r tests/conformance/python/requirements.txt
```

Each store trait has one contract that both of its implementations must satisfy:
`store::conformance` for documents and `auth::store::conformance` for accounts.
Those assertions run against the in-memory and the PostgreSQL implementation
alike, so a durable backend that disagrees about `create_time`, merge semantics,
batch atomicity, collection reads, or email uniqueness fails immediately rather
than showing up as odd SDK behaviour later. The PostgreSQL tests additionally
stop the server and start a new one, to prove documents (and every value type)
and accounts (and their password digests) come back unchanged.

`tests/local_auth_tests.rs` writes its HTTP requests by hand rather than using a
client crate, because the thing under test includes Fireup's own request
parsing: `Content-Length` handling, a body split across packets, a body that
never arrives, and a chunked body that must be refused.

The smoke tests are the layer that catches what our own tests cannot, because
they are not written against our idea of the contract. `tests/local-smoke/`
hands the official SDKs nothing but an emulator host and lets them choose every
URL, header, body shape, and error mapping. Two real divergences in the auth
surface were found exactly this way and are now fixed and regression-tested:
custom-token sign-in overwrote the account's stored custom claims, and it
reported the account's provider instead of `custom`. A passing count in our own
test suite would not have found either.

One exception, flagged so it is not mistaken for laziness:
`@google-cloud/datastore` has no handwritten surface for
`property_transforms` — `save()` cannot express an increment — so the transform
step of the Datastore smoke drives `DatastoreClient`, the generated `v1` client
the same package exports, and reads the result back through the handwritten
`datastore.get()`. Still the official library's own encoding and error mapping on
both halves.

Never point `FIREUP_TEST_POSTGRES_URL` at a database or role you do not own; the
shared guard in `tests/postgres_test_env.rs` refuses any role or database named
in `FIREUP_TEST_POSTGRES_DENY`. Locally the tests skip when no URL is set; under
CI (`CI` / `GITHUB_ACTIONS`) they fail instead — a silent skip would hide
Memory vs Postgres divergence. The `postgres store and pushdown suites` job in
`.github/workflows/ci.yml` sets the URL and runs `local_query_pushdown_tests`,
`local_datastore_pushdown_tests`, `local_postgres_store_tests`, and
`local_auth_postgres_tests` on every pull request.

The Rust tests can pass while the SDK test fails — the SDK picks its own RPCs
(`.get()` goes to `BatchGetDocuments`, `.set()` goes to `Commit`, a query goes to
`RunQuery`, `listDocuments()` goes to `ListDocuments` with `show_missing`) and
does its own serialization. Keep both.

Every layer also runs in CI, in `.github/workflows/local_firestore.yml`: the
Rust tests and the matrix/docs sync check, then the SDK smoke tests, then the
full conformance suite — each SDK job against the in-memory **and** PostgreSQL
stores, because "the matrix holds" has to be true of the durable backend too.
The conformance suite is re-runnable against a persistent database: every
resource name carries a run id, so a second run starts from a clean namespace
instead of tripping over the last one's documents.

Its triggers are commented out for now, matching `integration_tests.yml` — CI in
this repository is manual-only until the repo-wide re-enable, so run it with
`workflow_dispatch`. The Node layer of the conformance suite does run on every
pull request, as part of the fidelity regression gate below.

### Fidelity regression gate

The smoke suites above have a second job: they are the merge gate. Every pull
request runs `scripts/fidelity-smoke-gate.sh` in the `fidelity smoke gate
(official SDKs)` job of `.github/workflows/ci.yml`, a required check on `main`.
It runs the Firestore, Auth and Datastore smoke suites, and the Node
conformance runner (`tests/conformance/node/runner.mjs`, as `conformance/<store>`),
against the in-memory **and** PostgreSQL stores, and compares what passed with
[`tests/smoke-gate/baseline.json`](../../tests/smoke-gate/baseline.json): the
names of the checks that pass on `main`, per suite run (`firestore/memory`,
`auth/postgres`, …). After the baseline comparison it also runs the
**recorded fidelity oracle** offline replay
(`scripts/recorded-oracle-replay.sh`) — see [`RECORDED_ORACLE.md`](RECORDED_ORACLE.md).

- A check in the baseline that now fails, or no longer runs, fails the job. The
  log names each one as `REGRESSED <suite>: <check> (<reason>)`, and each is an
  annotation on the run. A check that disappears counts as failed. Renaming or
  deleting a check takes its protection with it, so that has to show in the
  diff.
- A new check, or a check that newly passes, never fails the job. The log lists
  it under `new` until the baseline includes it.

Each suite writes `{ suite, checks: [{ name, ok }] }` through
`tests/smoke-gate/results.mjs` after every check, so a suite that crashes or
hangs part-way still reports the checks it got through. The comparison rule has
its own tests: `node --test tests/smoke-gate/compare.test.mjs`.

Run the gate locally against a database you own. Use a fresh database for every
run: the Firestore smoke suite assumes an empty store, and on a store that
already holds a previous run's documents its query and listing checks fail.

```bash
FIREUP_SMOKE_POSTGRES_URL=postgresql://fireup@127.0.0.1:55433/fireup_gate \
  scripts/fidelity-smoke-gate.sh /tmp/fireup-smoke-results
```

**Updating the baseline.** Do this when a pull request adds checks you want
protected, or removes or renames one on purpose. Run the gate into a results
directory, then rewrite the baseline from it, and commit the diff with the
change that caused it:

```bash
node tests/smoke-gate/gate.mjs --update /tmp/fireup-smoke-results
git diff tests/smoke-gate/baseline.json
```

`--update` rewrites only the suite runs present in the results directory and
leaves the others as they are. To drop a suite run, edit the file by hand.
`compare.test.mjs` also fails if the baseline and the runs listed in
`scripts/fidelity-smoke-gate.sh` disagree. A reviewer should read every removed
line in `baseline.json` as a behaviour that stops being protected.

**The backlog behind the gate.** `tests/local-smoke-datastore/backlog.mjs`
holds Datastore checks that are not yet expected to pass. It runs as
`datastore-backlog/<store>`, which the baseline does not list, so it never fails
the gate. A failed check's results entry also carries the gRPC `error`, which
the gate ignores. The [triage role](TRIAGE.md) groups those failures by root
cause and files one fixer issue per group. A fix moves its checks into
`smoke.mjs` and the baseline, where the gate then protects them.

### Fidelity matrix coverage

The same job ties the smoke results to the [fidelity matrix](#fidelity-matrix).
Each smoke check names the matrix rows it asserts, by their id in
[`tests/conformance/matrix.json`](../../tests/conformance/matrix.json), under the
status it asserts them with:

```js
await check('create() on an existing document fails with ALREADY_EXISTS', async () => {
  // ...
}, { served: ['firestore.Commit'] })

await check('an unsupported query reports a clear UNIMPLEMENTED instead of hanging', async () => {
  // ...
}, { unimplemented: ['query.aggregations', 'firestore.RunAggregationQuery'] })
```

The conformance runner tags each probe with its own row and the status the
matrix gives it, so the probe is what proves each row the runner drives. A
probe that stops proving its row is a failed check in `conformance/memory` or
`conformance/postgres`.

The tags travel in the results file next to `ok`, and the gate fails, naming
the row, when:

- a row has no passing check tagged with its status — for a **served** row, a
  check that it works; for an `UNIMPLEMENTED` row, a check that the refusal is
  still an explicit error;
- a check asserts a row with a status the matrix no longer gives it — flipping
  a row means flipping the check that proves it;
- a check names a row id the matrix does not have.

Rows no smoke check proves yet are listed in
[`tests/smoke-gate/matrix-gaps.json`](../../tests/smoke-gate/matrix-gaps.json),
each with its status and the reason no check proves it yet. An entry stops
being accepted when its row gains a passing check, or when the row's status
changes, so the list cannot hide a flip or outlive its gap. Tag only what a
check's assertions would catch: `runTransaction() rolls back when the body
throws` is not tagged `firestore.Rollback`, because it still passes with
`Rollback` answering `UNIMPLEMENTED`.

The rule has its own tests, which also check every tag in the smoke sources
against `matrix.json` without starting a server:
`node --test tests/smoke-gate/matrix-coverage.test.mjs`.
