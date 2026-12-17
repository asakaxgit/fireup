# Fireup — a PostgreSQL-backed migrator and local data plane for Firestore/Datastore

[![CI](https://github.com/asakaxgit/fireup/actions/workflows/ci.yml/badge.svg)](https://github.com/asakaxgit/fireup/actions/workflows/ci.yml)
[![Coverage](https://github.com/asakaxgit/fireup/actions/workflows/coverage.yml/badge.svg)](https://github.com/asakaxgit/fireup/actions/workflows/coverage.yml)
[![line coverage](https://img.shields.io/badge/line%20coverage-%E2%89%A576%25-success)](#ci-and-coverage)
[![fidelity matrix](https://img.shields.io/badge/fidelity%20matrix-101%2F124%20served-informational)](docs/local/README.md#fidelity-matrix)
[![licence](https://img.shields.io/badge/licence-Apache--2.0-blue)](LICENSE)

Fireup takes a managed Firestore/Datastore export and gives you **both** halves
of a migration at once, on one PostgreSQL database:

- **The migrator** (`fireup import`) — parse the export, analyse and normalize
  the schema, and import it into real PostgreSQL tables you can query with
  Standard SQL.
- **The local data plane** (`fireup local`) — serve the published
  `google.firestore.v1` and `google.datastore.v1` gRPC APIs plus a subset of the
  published Identity Toolkit REST API on a single local port, over that same
  PostgreSQL store, so official Firebase/Google Cloud SDKs keep working against
  it unchanged.

That combination is the point. Application code that is not ready to stop being
a Firestore client talks to `fireup local`; the reporting, the constraints, and
the migration itself happen in SQL — same data, same connection string, no
second copy to keep in sync.

## Quickstart — switch your app onto Fireup

You do **not** change Firestore client code. Official SDKs already honour the
documented emulator host variables; Fireup listens on those same contracts.
Default port is `4589` so it can sit beside Google's Firebase emulators
(`8080`/`4000`) and floci-gcp (`4588`) without a port fight.

### 1. Start Fireup

**Easiest — Docker Compose** (needs Docker only):

```bash
git clone https://github.com/asakaxgit/fireup.git
cd fireup
docker compose up -d postgres fireup-local
curl -fsS http://127.0.0.1:4589/health
```

`GET /health` asks the store, so a `200` means the API *and* PostgreSQL are
reachable.

**Without Docker for the API** (still needs Postgres if you want durable data):

```bash
cargo build --release
# In-memory (empty until you write or seed):
./target/release/fireup local
# Or durable on the Compose Postgres:
docker compose up -d postgres
./target/release/fireup local \
  --postgres-url postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev \
  --project-id my-project
```

Match `--project-id` to the project id your SDK uses. The Compose service
defaults to `fireup-local` (`FIREUP_LOCAL_PROJECT_ID`).

### 2. Point your existing Firestore / Auth / Datastore clients

Unset any host that still aims at Google's emulators or production, then:

```bash
export FIRESTORE_EMULATOR_HOST=127.0.0.1:4589
export DATASTORE_EMULATOR_HOST=127.0.0.1:4589
export FIREBASE_AUTH_EMULATOR_HOST=127.0.0.1:4589
```

That is the whole switch. Node (`@google-cloud/firestore`,
`firebase-admin/firestore`), Python, Go, Java, and the Firebase client SDKs all
honour those variables and talk plaintext to Fireup instead of the cloud. No
Fireup-specific shim.

If you previously used Google's Firebase Emulator Suite, replace
`localhost:8080` (Firestore) / `localhost:9099` (Auth) — or whatever you had in
`firebase.json` — with `127.0.0.1:4589` for every service Fireup serves on that
one port.

### 3. Smoke-test that the switch worked

**Health and discovery** (no SDK required):

```bash
curl -fsS http://127.0.0.1:4589/health
curl -fsS http://127.0.0.1:4589/
```

**From your app** — same code path you use today, with the env vars above.
Both of the Node Firestore clients honour `FIRESTORE_EMULATOR_HOST` and need
no Fireup-specific shim (match `projectId` to `--project-id`):

`@google-cloud/firestore`:

```js
import { Firestore } from '@google-cloud/firestore'

const db = new Firestore({ projectId: 'fireup-local' })
await db.doc('demo/hello').set({ ok: true, at: new Date() })
const snap = await db.doc('demo/hello').get()
console.log(snap.data())
```

`firebase-admin/firestore` (set the env var *before* `initializeApp` — the
Admin SDK reads it at init, per Google's
[Connect your app to the Cloud Firestore Emulator](https://firebase.google.com/docs/emulator-suite/connect_firestore)
page):

```js
import { initializeApp } from 'firebase-admin/app'
import { getFirestore } from 'firebase-admin/firestore'

// Prefer exporting FIRESTORE_EMULATOR_HOST in the shell (step 2). If you must
// set it in process, do it before initializeApp:
// process.env.FIRESTORE_EMULATOR_HOST = '127.0.0.1:4589'

initializeApp({ projectId: 'fireup-local' })
const db = getFirestore()
await db.doc('demo/hello').set({ ok: true, at: new Date() })
const snap = await db.doc('demo/hello').get()
console.log(snap.data())
```

**Optional:** if you would rather switch in code than in the shell,
[`packages/fireup-admin`](packages/fireup-admin/README.md) is a thin helper.
`initializeFireupApp()` calls `firebase-admin`'s own `initializeApp` and
rewrites its Firestore client's endpoint to Fireup, with no variable exported.
Auth still uses `FIREBASE_AUTH_EMULATOR_HOST`, its only switch. After that,
every call is the Admin SDK's own. You don't need it; the official clients above
remain the documented path.

**Repo-bundled official-SDK smokes** (build Fireup, start a temporary server,
drive Google's clients):

```bash
scripts/smoke-local-firestore.sh
scripts/smoke-local-datastore.sh
scripts/smoke-local-auth.sh
scripts/smoke-local-rules.sh   # Security Rules, via @firebase/rules-unit-testing
```

What is served vs refused is the
[fidelity matrix](docs/local/README.md#fidelity-matrix). An unsupported call is
an explicit `UNIMPLEMENTED` (or a named Auth error), never a silent wrong
answer.

### 4. Optional — load a managed export, then hit it from the SDK

```bash
docker compose up -d postgres
cargo run -- local seed \
  --backup-file /path/to/export \
  --postgres-url postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev \
  --project-id my-project

cargo run -- local \
  --postgres-url postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev \
  --project-id my-project
```

Or run the full narrated path (export → SQL tables → live API → SQL again):

```bash
docker compose up -d postgres
scripts/demo-export-to-sql.sh
```

Details and fidelity gaps:
**[docs/local/END_TO_END.md](docs/local/END_TO_END.md)**. Flags, Auth surface,
and storage layout: **[docs/local/README.md](docs/local/README.md)**.

> **Local only.** Auth tokens are unsigned; anything that can reach the port can
> act as any principal. Do not publish `4589` beyond a development machine. See
> the independent-implementation note under
> [What Fireup is, and is not](#what-fireup-is-and-is-not).

## What Fireup is, and is not

Fireup is a **Postgres-backed local data plane plus an export migrator** — not a
general-purpose GCP emulator suite. It deliberately goes deep on export
fidelity, durable PostgreSQL storage, and SQL access, and deliberately does not
go wide: no GCS, Pub/Sub, Cloud Run, KMS, or the rest of the cloud surface.

If you need that breadth, a full local-cloud suite such as **floci-gcp** is the
right tool for it. The two **complement** each other rather than compete: a
local-cloud suite is not a migration tool, and Fireup is not an emulator suite.

**[docs/local/COMPARISON.md](docs/local/COMPARISON.md)** is the feature matrix —
Fireup, the Firebase Emulator Suite, and the production service — including the
places where Fireup serves less and the places where it is more faithful. Most
of the emulator column is **measured**: the conformance suite was pointed at the
emulator Google ships and the raw per-row answers are committed in
[`docs/local/measurements/`](docs/local/measurements/README.md).

> **Independent implementation.** `fireup local` implements **public** Google API
> contracts from public documentation and the public
> [googleapis](https://github.com/googleapis/googleapis) protobuf definitions.
> It is **not** the Firebase Emulator Suite, is **not** affiliated with or
> endorsed by Google, and contains no code or behaviour derived from proprietary
> Google binaries. Its auth tokens are unsigned and it ships no Google key
> material; it is for local development only. See
> [`docs/licenses/FIREBASE_GCP_LOCAL.md`](docs/licenses/FIREBASE_GCP_LOCAL.md)
> for the licence and attribution ledger.

## Features

### Migrator

- Parse managed Firestore/Datastore export trees (LevelDB log framing, legacy
  `EntityProto` and `google.datastore.v1.Entity` payloads)
- Automatic schema analysis and normalization (1NF/2NF/3NF)
- Direct PostgreSQL import with generated, reviewable DDL
- Query imported tables with **PostgreSQL** (standard SQL clients, real Postgres
  types) — Fireup does not ship its own SQL engine
- Comprehensive logging and error handling
- Docker-based development environment

### Local data plane

- `google.firestore.v1.Firestore`: document CRUD, structured queries,
  transactions, batch writes, and realtime `onSnapshot()` listeners — 13 of the
  17 RPCs, with the rest an explicit `UNIMPLEMENTED`
- `google.datastore.v1.Datastore`: `Lookup`, `RunQuery`, `Commit`,
  transactions, id allocation — over the *same* rows, since kinds map to
  collections
- Identity Toolkit (Firebase Auth) email/password, custom-token, and anonymous
  sign-in plus the Admin SDK account surface
- One port for all of it, gRPC and HTTP/1.1 on the same listener
- In-memory, or durable in PostgreSQL and legible to SQL
- Seed it straight from an export: `fireup local seed`
- Every unsupported feature is an explicit error, never a wrong answer — see the
  [fidelity matrix](docs/local/README.md#fidelity-matrix)
- Shadow-test it on real traffic: `fireup shadow` answers from your current
  backend (an emulator, or production Firestore), mirrors each call to Fireup,
  and reports every difference — see
  [docs/local/SHADOW.md](docs/local/SHADOW.md)

## Migrator CLI

```bash
# Validate a backup / export tree
fireup validate --backup-file /path/to/export

# Analyse schema and generate DDL
fireup analyze --backup-file /path/to/export --output schema.sql

# Import into PostgreSQL
# (5433 is the host port docker compose publishes; see docker-compose.yml)
fireup import --backup-file /path/to/export \
  --postgres-url postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev
```

From a source checkout, prefix with `cargo run --` (or use
`./target/release/fireup` after `cargo build --release`).

## No internal SQL query engine (by design)

Fireup does **not** implement a custom SQL parser, planner, or SQL API. An early
spec asked for one; the shipped design replaces it with direct PostgreSQL
integration. Application SDKs keep using Firestore/Datastore APIs via
`fireup local`; reporting and ad-hoc SQL use PostgreSQL on the same database.

Details: [ADR 001](docs/decisions/001-no-sql-query-engine.md) ·
[FAQ](docs/FAQ.md) · [PROJECT_STATUS.md](PROJECT_STATUS.md) (Requirement 3).

## PostgreSQL client connection

Once data is imported (or written through `fireup local`), connect with any
standard client:

```bash
psql -h localhost -p 5433 -U fireup -d fireup_dev
\dt fireup_data.*
SELECT * FROM fireup_data.cities LIMIT 10;
```

Connection string:

```
postgresql://fireup:fireup_dev_password@localhost:5433/fireup_dev
```

Tables from `fireup import` land in `fireup_data` (see `init.sql`). Document
plane rows live in `fireup_local_documents` — see
[docs/local/END_TO_END.md](docs/local/END_TO_END.md#step-6--sql-on-the-same-database).

`fireup_data.import_summary` used to be suggested here. The container never
created it, nothing ever wrote the `fireup_data.import_audit` table it read,
and both were deleted in #120 — see
[DEPLOYMENT.md](DEPLOYMENT.md#what-this-file-no-longer-claims). Import
auditing lives in `fireup::monitoring` and is not queryable from SQL. By
default it is held in memory; pass `--audit-log <FILE>` to append every entry
to a JSON Lines file that is synced on each write and read back on the next
start.

### Using pgAdmin

1. Create a new server connection:
   - Host: localhost
   - Port: 5433
   - Database: fireup_dev
   - Username: fireup
   - Password: fireup_dev_password

2. Navigate to `fireup_dev` → `Schemas` → `fireup_data` to see imported tables

## Troubleshooting

1. **PostgreSQL connection refused**
   - Ensure Docker is running: `docker compose ps`
   - Check port availability: `netstat -an | grep 5433` (or `lsof -i :5433`)

2. **SDK still hits production or Google's emulator**
   - Confirm the three `*_EMULATOR_HOST` variables in the **same** process that
     starts your app (shell, IDE run config, container env).
   - Confirm `projectId` matches `--project-id` / `FIREUP_LOCAL_PROJECT_ID`.

3. **Permission denied errors**
   - Verify PostgreSQL user permissions in `init.sql`
   - Check Docker volume permissions

4. **Out of memory during import**
   - Reduce batch size via CLI flags (see `fireup import --help`)
   - Increase Docker memory limits in `docker-compose.yml`

5. **An SDK read returns a map where you expected a timestamp, blob, geo point,
   or document reference**
   - `fireup local seed` restores those four from the export parser's
     `__fireup_type__` tags, so a map means the tag was not one Fireup knows —
     check the stored row and re-seed with a current build. See
     [docs/local/END_TO_END.md](docs/local/END_TO_END.md#what-seeding-does-with-datastore-value-types).

6. **An SDK call fails with `UNIMPLEMENTED`**
   - Expected for gaps: check the
     [fidelity matrix](docs/local/README.md#fidelity-matrix) before treating it
     as a bug.

## Documentation

| Document | What is in it |
|---|---|
| [docs/FAQ.md](docs/FAQ.md) | Common questions, including how to query without a Fireup SQL engine |
| [docs/decisions/001-no-sql-query-engine.md](docs/decisions/001-no-sql-query-engine.md) | ADR: no internal SQL query engine |
| [docs/decisions/reassessment-sql-query-engine.md](docs/decisions/reassessment-sql-query-engine.md) | Intake + quarterly cadence for re-assessing ADR 001 |
| [docs/local/END_TO_END.md](docs/local/END_TO_END.md) | The end-to-end workflow: export → SQL tables → live API → SQL, and its fidelity gaps |
| [docs/local/README.md](docs/local/README.md) | `fireup local`: flags, fidelity matrix, auth surface, storage layout, tests |
| [docs/local/SHADOW.md](docs/local/SHADOW.md) | `fireup shadow`: mirror live SDK traffic to Fireup and report where it answers differently |
| [PROJECT_STATUS.md](PROJECT_STATUS.md) | What is proven, what is not, and the residual risks |
| [CHANGELOG.md](CHANGELOG.md) | Notable changes, including the SQL-engine design announcement |
| [DEPLOYMENT.md](DEPLOYMENT.md) | Running the migrator against the local PostgreSQL container: compose defaults, the `.env` renames that break it, where rows land, live and inert configuration |
| [docs/INTEGRATION_TESTING.md](docs/INTEGRATION_TESTING.md) | The integration test suite |
| [docs/licenses/FIREBASE_GCP_LOCAL.md](docs/licenses/FIREBASE_GCP_LOCAL.md) | Licence and attribution ledger for everything Google/Firebase-related |
| [docs/licenses/CARGO_LICENSE_AUDIT.md](docs/licenses/CARGO_LICENSE_AUDIT.md) | `cargo license` audit that cleared Apache-2.0 for the dependency tree |
| [tests/fixtures/README.md](tests/fixtures/README.md) | The managed-export fixtures and their binary format |

## For contributors

### Prerequisites

- Rust 1.70+
- Docker and Docker Compose
- Git

### Development setup

```bash
git clone https://github.com/asakaxgit/fireup.git
cd fireup
cp .env.example .env
docker compose up -d postgres
cargo build
cargo run -- --help
```

### Project structure

```
src/
├── main.rs              # CLI entry point
├── error.rs             # Error handling
├── types.rs             # Core data structures
├── monitoring.rs        # Logging and monitoring
├── leveldb_parser/      # LevelDB parsing functionality
├── schema_analyzer/     # Schema analysis and normalization
├── data_importer/       # PostgreSQL import functionality
├── protos/              # Stubs generated from the public googleapis protos
└── local/               # The local data plane (`fireup local`)
    ├── mod.rs           # Server wiring and protocol multiplexing
    ├── firestore.rs     # google.firestore.v1.Firestore
    ├── datastore.rs     # google.datastore.v1.Datastore
    ├── auth/            # Identity Toolkit (Firebase Auth)
    ├── store.rs         # The Store trait, MemoryStore, conformance suite
    ├── postgres_store.rs# The durable Store implementation
    ├── seed.rs          # export → store
    └── ...              # See docs/local/README.md#layout
└── shadow/              # The shadow-testing proxy (`fireup shadow`)

demo/                    # The end-to-end demo's SDK and SQL halves
docs/local/              # Local data plane documentation
proto/google/            # Vendored public googleapis .proto files (Apache-2.0)
```

### Environment variables

Copy `.env.example` to `.env`. It configures the Docker Compose services, not
the binary:

```bash
# Read by docker-compose.yml
POSTGRES_PORT=5433                  # host port; the container always listens on 5432
POSTGRES_PASSWORD=fireup_dev_password
POSTGRES_DB=fireup_dev              # do not rename: init.sql hardcodes it
POSTGRES_USER=fireup                # do not rename: init.sql grants to this role
```

Renaming either of the last two aborts the container's first-run
initialization; both error messages are measured in
[DEPLOYMENT.md](DEPLOYMENT.md#do-not-rename-the-database-or-the-user). The CLI
itself is configured by flags — `--postgres-url`, `--batch-size`,
`--max-connections`, `--timeout`, `--log-level` — plus `PGPASSWORD`/`PGUSER`
when the URL omits them. `DATABASE_URL`, `RUST_LOG` and the `FIREUP_*`
variables are read by nothing; see
[DEPLOYMENT.md §3](DEPLOYMENT.md#3-the-knobs-that-exist).

### Running tests

```bash
cargo test
cargo test -- --nocapture
cargo test leveldb_parser

# The local data plane, over real gRPC and real HTTP/1.1
cargo test --test local_firestore_tests --test local_datastore_tests --test local_auth_tests

# Official client SDKs against a live server
scripts/smoke-local-firestore.sh
scripts/smoke-local-datastore.sh
scripts/smoke-local-auth.sh
scripts/smoke-local-rules.sh   # Security Rules, via @firebase/rules-unit-testing
```

Durable-store tests skip unless you point them at a dedicated database you own;
see [docs/local/README.md#tests](docs/local/README.md#tests).

### CI and coverage

Two workflows run on every commit, and the badges at the top of this file are
those two plus two numbers:

| Badge | What it actually means |
|---|---|
| **CI** | [`ci.yml`](.github/workflows/ci.yml) — two jobs. `test`: build plus every suite that needs nothing but a Rust toolchain — unit tests, the local data plane over real gRPC/HTTP, export parsing, the CLI and library surface, and the docs-vs-matrix checks. Red there means the code is broken, not that a service failed to start. `deny`: the supply-chain gate below. The badge is red if either fails. |
| **Coverage** | [`coverage.yml`](.github/workflows/coverage.yml) — runs `scripts/coverage.sh` and **fails under 76% line coverage**. The full HTML report is attached to each run as the `coverage-report` artifact, and the summary table is printed in the run's summary. |
| **line coverage** | The enforced floor, not a live reading. A number nobody checks drifts; a floor that fails the build does not. The real figure for a commit is in that run's summary. |
| **fidelity matrix** | How many of the documented `fireup local` behaviours are served, from [`tests/conformance/matrix.json`](tests/conformance/matrix.json). `cargo test --test fidelity_matrix_tests` fails if the badge and the matrix disagree, so it cannot go stale. |

```bash
scripts/coverage.sh          # the same thing CI runs; report in target/coverage/
scripts/coverage.sh --open   # ... and open the HTML report
FIREUP_COVERAGE_MIN=80 scripts/coverage.sh
```

It needs `cargo install cargo-llvm-cov --locked` and `rustup component add
llvm-tools-preview` once. Scope is the `--lib` unit tests, which is why the
number is a floor rather than a boast: the suites that need PostgreSQL, Node, or
a running server are not counted, so the figure means the same thing on every
machine.

### Supply chain

[`deny.toml`](deny.toml) is the policy; the `deny` job in
[`ci.yml`](.github/workflows/ci.yml) enforces it on every commit. Run exactly
what CI runs:

```bash
cargo install cargo-deny --locked   # once; or grab the prebuilt release binary
cargo deny --locked check -D advisory-not-detected advisories licenses bans sources
```

Four checks, and what each one is for:

| Check | Policy |
|---|---|
| **advisories** | RustSec vulnerabilities and yanked crates. Every advisory fails the build unless it is listed in `[advisories] ignore` with a written reason. Today that list is empty. Both past exceptions were removed by the change that fixed them: `RUSTSEC-2026-0258` in `h2 0.3.27` by the tonic 0.13 / prost 0.13 migration, and `RUSTSEC-2026-0543` (`chrono` unmaintained) by the move to jiff. |
| **licences** | Permissive only — the enforced form of the audit in [`docs/licenses/CARGO_LICENSE_AUDIT.md`](docs/licenses/CARGO_LICENSE_AUDIT.md). A dependency carrying a copyleft-only licence fails the build. |
| **bans** | Wildcard version requirements fail. Duplicate major versions only warn: the tree has eleven of them from transitive pins, none of Fireup's doing. |
| **sources** | crates.io only. A git or unknown-registry dependency fails. |

`cargo audit` is deliberately **not** used. It reads the same RustSec database
as `cargo deny check advisories`, so running both reports every vulnerability
twice; cargo-deny also covers licences, duplicates, and provenance in one
binary.

The checks were verified to actually bite, not just to pass — see the negative
controls recorded in [`docs/licenses/CARGO_LICENSE_AUDIT.md`](docs/licenses/CARGO_LICENSE_AUDIT.md#how-this-is-enforced).

The two older workflows — [`local_firestore.yml`](.github/workflows/local_firestore.yml)
(the official-SDK conformance suite) and [`integration_tests.yml`](.github/workflows/integration_tests.yml)
— are still `workflow_dispatch` only. Turning them on is a separate decision
from adding a badge: `integration_tests.yml` gates on `cargo fmt --check` and
`cargo clippy -D warnings`, both of which currently fail on `main`.

### Docker commands

```bash
docker compose up -d postgres
docker compose logs -f postgres
docker compose down
docker compose down -v && docker compose up -d postgres   # reset data
```

### Logging

The application uses structured logging with the `tracing` crate:

- Set `RUST_LOG=debug` for verbose output
- Set `RUST_LOG=fireup=info` for application-specific logs
- Logs include structured fields for filtering and analysis

## License

Licensed under the [Apache License, Version 2.0](LICENSE).

```
Copyright 2025-2026 Saks Industries

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

**Trademarks.** The Fireup name, mark, lockup and visual identity are **not**
licensed under Apache-2.0 — see [`TRADEMARKS.md`](TRADEMARKS.md), which also
says what you may do without asking (describing compatibility, attributing a
fork). Using the code does not grant permission to use the brand. The asset
masters and the marketing site built from them are held privately by Saks
Industries and are not in this repository.

Third-party material is recorded in
[docs/licenses/FIREBASE_GCP_LOCAL.md](docs/licenses/FIREBASE_GCP_LOCAL.md) — most
notably the `.proto` definitions under `proto/google/`, vendored unmodified from
[googleapis](https://github.com/googleapis/googleapis) (Apache-2.0) at a pinned
commit. The dependency-tree audit that cleared Apache-2.0 for this repo is in
[docs/licenses/CARGO_LICENSE_AUDIT.md](docs/licenses/CARGO_LICENSE_AUDIT.md).
Fireup is an independent implementation of public Google API contracts and is
not affiliated with or endorsed by Google.
