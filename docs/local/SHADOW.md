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
  results are blanked, and so are ids each side allocated itself (Datastore
  `AllocateIds` and keys allocated in `Commit`).
- **Kept as present or absent:** transaction ids, page tokens, and cursors. The
  bytes are each side's own. Whether a value came back at all is part of the
  contract: an empty `next_page_token` means there are no more pages.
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

## Ordering and latency

The proxy waits for both answers before it replies to the client. Calls the
application makes one after another therefore reach the shadow in the same
order, and the shadow sees the same sequence of states as the primary.
Server-streaming calls (`RunQuery`, `BatchGetDocuments`, …) are read to the end
on both sides before the primary's stream is replayed to the client. The cost
is that every call takes as long as the slower side, bounded by
`--shadow-timeout-ms`. That suits a test environment, not production.

Calls the application makes **concurrently** have no order between them, and
each backend is free to apply them in a different one. When concurrent calls
touch the same document, the answers to individual calls can differ even
though both backends end in the same state. These divergences are real, and
the proxy reports them rather than hiding them. Read them as "ordered
differently", not "wrong". For example, the official Node SDK smoke test
(`tests/local-smoke/smoke.mjs`) fires ten concurrent `increment(1)` commits at
one document. Run through the proxy against two `fireup local` servers, it
passed 51/51 checks, and the proxy left 4 `Listen` streams unshadowed. Every
divergence the proxy reported came from those ten commits: some commits
returned a different counter value on each side. Two runs reported 8 and 10
such divergences, with 104 and 102 calls matched. The counter document ended
at `hits: 10` on both backends.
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
- **Ids allocated by the server.** These are left out of the comparison but
  not paired. A later Datastore read by an id that the primary allocated finds
  nothing on the shadow and diverges. Use named keys, or client-allocated ids,
  for entities you want to compare reads of.
- **Plaintext metadata.** A `host:port` backend is dialled in plaintext, as
  emulators and `fireup local` expect. Client request metadata, including
  `authorization`, goes to the shadow, and to the primary unless
  `--primary-token-command` replaces it. Point `--shadow` only at a host you
  would trust with the primary's traffic.

## Tests

`tests/shadow_proxy_tests.rs` runs two in-memory `fireup local` servers behind
the proxy. It covers agreement and mirroring, a planted divergence (the client
still gets the primary), Firestore and Datastore transactions, page-token and
cursor paging, a shadow that is down, error-code comparison, HTTP/1.1 relay,
the report file, that the token command's token reaches the primary and never
the shadow, and that a token command refuses a non-loopback bind unless
`--allow-non-loopback` is passed. Unit tests for the views and the pairing live next to the code
in `src/shadow/`.

The official SDK smoke tests have also been run through the proxy against two
`fireup local` servers. They are not part of CI:

| Suite | Checks | Calls matched | Diverged | Unshadowed |
|---|---|---|---|---|
| `tests/local-smoke/smoke.mjs` (`@google-cloud/firestore`) | 51/51 | 104 | 8, all concurrent increments (above) | 4 (`Listen`) |
| `tests/local-smoke-datastore/smoke.mjs` (`@google-cloud/datastore`) | 30/30 | 47 | 0 | 0 |

Against production, without credentials on the test host: the Node SDK read a
document through the proxy with `--primary https://firestore.googleapis.com`
and a placeholder token. Google answered `UNAUTHENTICATED` (code 16), which
shows the TLS connection works and that the token command's value is what
reached it. The shadow answered normally, and the proxy reported the call as
diverging. A run with real credentials has not been recorded here.
