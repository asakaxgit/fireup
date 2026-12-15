# Shadow testing — `fireup shadow`

`fireup shadow` is a proxy for trying Fireup on an application's real traffic
without trusting it with that traffic yet. The application talks to the proxy.
The proxy forwards every call to the backend the application already uses, the
**primary**, and answers with the primary's response unchanged. It sends the
same call to the **shadow**, normally `fireup local`, compares the two answers,
and records every call where they differ.

The application only ever sees the primary. If the shadow is wrong, slow or
down, the application still works, and the difference goes in the report.

```
              ┌──────────── fireup shadow :4590 ────────────┐
 SDK ───────▶ │ forward ──▶ primary  (answers the client)   │
              │ mirror  ──▶ shadow   (compared, never seen) │
              │ compare ──▶ report   (log + JSON Lines)     │
              └─────────────────────────────────────────────┘
```

## Run it

```bash
# The backend under test. In memory is fine; use --postgres-url to keep the data.
fireup local --port 4589 &

# The proxy, in front of the backend the application uses today. Here that is
# an emulator on :8080.
fireup shadow --primary 127.0.0.1:8080 --shadow 127.0.0.1:4589 \
  --report shadow.jsonl

# Point the application at the proxy instead of the primary.
export FIRESTORE_EMULATOR_HOST=127.0.0.1:4590
export DATASTORE_EMULATOR_HOST=127.0.0.1:4590
```

Start both backends with the same data. A shadow that begins empty diverges on
every read of a document it never saw. Seed it from the same export the primary
holds (`fireup local seed`), or start both empty and let the application write
through the proxy.

| Flag | Default | Meaning |
|---|---|---|
| `--primary ADDRESS` | required | Backend whose answers the client receives: `host:port` (plaintext) or `https://host[:port]` (TLS) |
| `--shadow ADDRESS` | required | Backend under test, in the same form |
| `--primary-token-command CMD` | none | Shell command that prints an OAuth access token. The primary's `authorization` becomes `Bearer <token>` |
| `--primary-quota-project ID` | none | Sent to the primary as `x-goog-user-project` |
| `--host`, `--port` | `127.0.0.1`, `4590` | Where the proxy listens. Keep it on loopback: the proxy checks no credential, so anything that can reach the port can read and write both backends |
| `--allow-non-loopback` | off | Bind a non-loopback `--host` even with `--primary-token-command`. Without it, that combination is refused |
| `--report FILE` | none | Append every divergence to this file as JSON Lines |
| `--shadow-timeout-ms` | `30000` | How long the shadow may take on one call before the call counts as diverging |

Each divergence is logged at `warn`, and with `--report` it is also appended as
one line:

```json
{"at":"2026-12-09T06:12:03.418Z","method":"google.firestore.v1.Firestore/RunQuery","request":"RunQueryRequest { … }","primary":"QueryView { … }","shadow":"QueryView { … }"}
```

`primary` and `shadow` are the two answers as they were compared, described
below, so the difference that counted is what the line shows. On Ctrl-C the
proxy logs how many calls matched, diverged, and passed through unshadowed.

The report lines and the `warn` log lines hold request and document contents.
On unix a new report file is created readable by its owner only; an existing
file keeps its permissions.

## Production Firestore as the primary

The primary can be the real Firestore service, so Fireup is compared against
Google's answers rather than an emulator's:

```bash
fireup local --port 4589 &

fireup shadow --primary https://firestore.googleapis.com --shadow 127.0.0.1:4589 \
  --primary-token-command 'gcloud auth print-access-token' \
  --primary-quota-project my-project \
  --report shadow.jsonl

export FIRESTORE_EMULATOR_HOST=127.0.0.1:4590
export GOOGLE_CLOUD_PROJECT=my-project   # the SDK's project id must be the real one
```

- **TLS.** An `https://` address is dialled over TLS, checked against the
  system's root certificates. A bare `host:port` stays plaintext.
- **Credentials.** An SDK pointed at the proxy is in emulator mode, so the
  `authorization` it sends (`Bearer owner` from the server SDKs) is not a real
  credential, and production rejects it. `--primary-token-command` replaces it
  on the primary's copy of each call with the token the command prints. The
  command runs through `sh -c` (`cmd /C` on Windows), and again at most every
  five minutes. If it fails, the client's call fails with `UNAVAILABLE` and
  neither backend sees it. The command's error goes to the proxy log.
- **The token never reaches the shadow.** The shadow gets the client's metadata
  as it arrived. Report lines and divergence logs hold request messages, not
  metadata, so the token is not written there either.
- **Quota project.** User credentials (`gcloud auth login`) need a project to
  bill quota to. `--primary-quota-project` sends it as `x-goog-user-project`.
  A service account token does not need it.
- **Security Rules do not apply.** Every call reaches production with the
  token command's identity, which IAM authorizes as that principal, so a web
  or mobile client's calls are not checked against its rules. Compare data
  access, not rules enforcement.
- **One API per primary.** Production Datastore is a different host
  (`https://datastore.googleapis.com`). To shadow both APIs, run one proxy for
  each, and point `FIRESTORE_EMULATOR_HOST` and `DATASTORE_EMULATOR_HOST` at
  the matching proxy.
- **HTTP/1.1 is not relayed** to a TLS primary. Such connections are closed.

The proxy reads and writes production with the token's permissions, and
everything the application does reaches it. **The token's principal limits
the damage, not the project.** The client names the project in every request
path, so `GOOGLE_CLOUD_PROJECT` and `--primary-quota-project` choose nothing
the token cannot already reach. Use a service account that holds
`roles/datastore.user` on the test project and nothing else, and print its
token, for example with
`gcloud auth print-access-token --impersonate-service-account=SA_EMAIL`. Do
not use your own `gcloud auth login` token: it reaches every project you can.

Loopback is not a boundary between users. Every local user and process on the
host can connect to `127.0.0.1` and act as the token's principal, so run the
proxy on a machine only you use. With a token command, `fireup shadow`
refuses a non-loopback `--host` unless `--allow-non-loopback` is passed.

Start the shadow from the same data. `gcloud firestore export` and then
`fireup local seed` gives `fireup local` the production documents.

## What is compared

Two correct backends still disagree on plenty a client cannot rely on, so each
answer is compared through a view:

- **Left out:** create, update, read and commit times, Datastore versions,
  execution statistics, and Datastore `index_updates`. `serverTimestamp`
  results in a write's own answer are blanked, and so are ids each side
  allocated itself: the last id in a key from Datastore `AllocateIds` (the
  ids of its ancestors came from the request and are compared), and the key
  a Datastore `Commit` allocated, which the shadow never allocates (see
  below).
- **Swapped back to the primary's:** a `serverTimestamp` value the shadow
  stored, when a later read returns it. See below.
- **Kept as present or absent:** transaction ids, page tokens, and cursors,
  including each Datastore query result's cursor and `skipped_cursor`. The
  bytes are each side's own. Whether a value came back at all is part of the
  contract: an empty `next_page_token` means there are no more pages.
- **NaN equals NaN.** A double that is NaN on both sides matches.
- **Compared as a set:** `BatchGetDocuments` results and Datastore `Lookup`
  results, which the API returns in no particular order.
- **Query results:** documents and skipped counts only. Progress messages that
  carry nothing but a read time are left out.
- **Errors:** status code only. Messages are free text.

## Transactions, pages, and cursors

The primary and the shadow mint their own transaction ids, page tokens, and
Datastore query cursors, and the client only ever holds the primary's. When both
sides answer with one, the proxy records the pair. When the client sends the
primary's value back, the shadow's copy of the request carries the shadow's
own. This is why a transaction, a paged `ListDocuments`, or a Datastore query
paged by `end_cursor` runs on both sides instead of failing on the shadow from
the second call onward.

Pairs are kept in memory, at most 10,000 of each kind, oldest forgotten first.
If the client sends a value the proxy never paired, it goes to the shadow
unchanged. The shadow's error is then reported as a divergence; the proxy does
not guess.

## What the shadow takes from the primary

The shadow's copy of a call is sent after the primary has answered, so it can
carry what the primary settled. Without this, the first server-chosen value
would make every later call that uses it diverge.

- **Ids the primary picked.** A `CreateDocument` without a document id, and
  a Datastore `Commit` that inserts or upserts under an incomplete key, reach
  the shadow with the id the primary chose. Later reads and writes by that
  name or key find the same document or entity on both sides. The shadow's
  own id generation is not tested this way.
- **Update times and versions in preconditions.** Each side stamps a write
  from its own clock. The proxy pairs the two stamps for each document or
  entity whenever both sides return them: from a write's results, and from
  every document or entity a read returns. A precondition on `update_time`
  (Firestore `current_document`, Datastore `update_time` or `base_version`)
  that the client copied from a primary answer reaches the shadow with the
  shadow's own stamp for that document.
- **Server timestamps in later reads.** When a write's `serverTimestamp`
  transform returns a time on each side, the proxy pairs the two for that
  field of that document or entity. A later read has the shadow's time in
  that field swapped for the primary's before the answers are compared, as
  long as the field still holds it. A later write that replaces the field
  (through its mask, by replacing or deleting the whole document or entity,
  or with another transform) drops the pairing, so a timestamp the client
  writes itself is compared as written. The shadow still stores its own time;
  only the comparison treats the two as one.

Update times and versions are paired per document or entity, and server
timestamps per field, for at most 10,000 documents or entities of each kind,
oldest forgotten first. Datastore entities are told apart by project,
database, namespace and key path; a key that leaves its project or database
unset takes the request's. A precondition or server timestamp whose pairing was
forgotten, or never seen (a document seeded on both sides and not read
through the proxy since), reaches the comparison unchanged and diverges.

## Ordering and latency

The proxy replies to the client as soon as the primary answers. The shadow's
copy of the call runs in the background, so a slow or stalled shadow adds no
latency to the application. Server-streaming calls (`RunQuery`,
`BatchGetDocuments`, …) are read to the end from the primary and then replayed
to the client, so they take as long as the primary's whole stream.

Background calls still reach the shadow in the order the application made
them, where it made them one after another. A shadow call waits for every
shadow call that was still running when its request reached the proxy. Only
then does it swap in the shadow's own transaction id, page token, or cursor.
So when the application commits with a transaction id it just got, or reads
a document it just wrote, the shadow has already begun that transaction or
applied that write.

At most 1,024 shadow calls run at once. Past that, the shadow is too far
behind, and further calls go to the primary only. They are counted as
unshadowed and logged at `warn`. A transaction whose begin was not shadowed
then diverges on the shadow. The shadow's copy of a call carries the client's
deadline, if the client set one, as well as `--shadow-timeout-ms`.

The report lags the application by however far behind the shadow is. On
Ctrl-C the proxy gives running shadow calls up to five seconds to be compared
before it logs the totals.

Calls the application makes **concurrently** have no order between them, and
each backend is free to apply them in a different one. When concurrent calls
touch the same document, the answers to individual calls can differ even
though both backends end in the same state. These divergences are real, and
the proxy reports them rather than hiding them. Read them as "ordered
differently", not "wrong". For example, the official Node SDK smoke test
(`tests/local-smoke/smoke.mjs`) fires ten concurrent `increment(1)` commits at
one document. Run through the proxy against two `fireup local` servers, it
passed 51/51 checks, and the proxy left 4 `Listen` streams unshadowed. Most
divergences came from those ten commits: some commits returned a different
counter value on each side. Runs have reported 8 to 10 of them. The counter
document ended at `hits: 10` on both backends.
To shadow-test without this effect, run the application's concurrent writers
one at a time.

## Not shadowed

- **`Listen` and `Write`.** These bidirectional streams go to the primary only
  and are counted as unshadowed. A listener never ends, and when each side
  delivers a change is a matter of timing, not of contract. The writes a
  listener sees still reach the shadow through the RPCs that made them.
- **HTTP/1.1** (the Auth REST surface, `/health`). These connections are
  relayed to a plaintext primary byte for byte, and closed when the primary is
  TLS. Point `FIREBASE_AUTH_EMULATOR_HOST` wherever the application already
  points it.
- **Ids from `AllocateIds`.** Each side allocates its own, and the answers
  are compared as allocated, not by value. An entity the client then writes
  under an allocated id reaches both sides under the primary's id, so the
  shadow holds it under an id it never allocated itself.
- **Server timestamps in queries.** A query that filters or orders on a
  server-set time compares the shadow's own times, so it can select or order
  documents differently from the primary.
- **Plaintext metadata.** A `host:port` backend is dialled in plaintext, as
  emulators and `fireup local` expect. Client request metadata, including
  `authorization`, goes to the shadow, and to the primary unless
  `--primary-token-command` replaces it. Point `--shadow` only at a host you
  would trust with the primary's traffic.

## Tests

`tests/shadow_proxy_tests.rs` runs two in-memory `fireup local` servers behind
the proxy. It covers agreement and mirroring, a planted divergence (the client
still gets the primary), Firestore and Datastore transactions, page-token and
cursor paging, a shadow that is down, a shadow that never answers (the
client's short deadline is still met), a slow shadow that still gets a
transaction and a read-after-write in order, an update-time precondition
copied from a commit and from a read, a server timestamp read back, a
document created without an id, a Datastore insert under an incomplete key
read back and updated under an update-time guard, error-code comparison, a
listing
over tonic's 4 MiB default, HTTP/1.1 relay and its shutdown, the report file,
that the token command's token reaches the primary and never the shadow, and
that a token command refuses a non-loopback bind unless
`--allow-non-loopback` is passed. Unit tests for the views and the pairing live
next to the code in `src/shadow/`.

The official SDK smoke tests have also been run through the proxy against two
`fireup local` servers, one after the other through one proxy. They are not
part of CI:

| Suite | Checks | Diverged | Unshadowed |
|---|---|---|---|
| `tests/local-smoke/smoke.mjs` (`@google-cloud/firestore`) | 51/51 | 12: 9 concurrent increments (above), 3 reads of a `serverTimestamp` field | 4 (`Listen`) |
| `tests/local-smoke-datastore/smoke.mjs` (`@google-cloud/datastore`) | 30/30 | 1, a read of a server-set timestamp | 0 |

Together, 146 calls matched. Every divergence is one of the expected kinds
described above. The timestamp reads differ by a millisecond: the shadow
applies each write a moment after the primary does. These runs predate the
proxy swapping server timestamps back to the primary's, and have not been
repeated since; the timestamp divergences should no longer appear.

Against production, without credentials on the test host: the Node SDK read a
document through the proxy with `--primary https://firestore.googleapis.com`
and a placeholder token. Google answered `UNAUTHENTICATED` (code 16), which
shows the TLS connection works and that the token command's value is what
reached it. The shadow answered normally, and the proxy reported the call as
diverging. A run with real credentials has not been recorded here.
