# Validating against a live managed export

The fixtures under `tests/fixtures/` are format-correct, but they were generated
to match the published format rather than captured from a project. Before
Fireup can claim production readiness, a managed export taken from a real
Firestore database has to pass `fireup validate`, `analyze` and `import` with
every document accounted for. This page is the runbook for that check.

**Status: not run yet.** Read the prerequisite below first.

## Prerequisite: billing on the capture project

Google's export guide says that only projects with billing enabled can use
managed export and import, so a Firebase project has to be on the Blaze plan:
[Export and import data](https://firebase.google.com/docs/firestore/manage-data/export-import),
under "Before you begin". The same section asks for a Cloud Storage bucket, plus
the *Cloud Datastore Import Export Admin* role (or Owner / Cloud Datastore Owner)
and *Storage Admin* on that bucket.

The oracle sandbox from [RECORDED_ORACLE.md](RECORDED_ORACLE.md) can't take a
managed export today. It runs on the Spark plan with no billing account, and its
service account holds only `roles/datastore.user`. Under the board's constraints
for that sandbox (#139), the budget ceiling is $0 cash and no billing account may
be attached. Capturing a live export therefore needs one of these board
decisions:

- attach billing to `fireup-oracle-firestore`, grant the export and bucket
  roles, and create one bucket; or
- use a separate, short-lived Blaze project just for the capture, then delete it.

At this size (a few hundred documents), the export's reads and the bucket's
storage fall inside the published free tiers. Even so, a billing account has to
exist, and that is what the current constraint rules out.

## The dataset

`tests/recorded-oracle/live-export-seed.mjs` writes a fixed synthetic dataset,
so the counts the export has to reproduce are known in advance:

| Kind | Documents | Shape |
|---|---|---|
| `fireup_live_users` | 40 | One field of every value type: string, integer, double, boolean, null, timestamp, geopoint, array, map, bytes |
| `fireup_live_orders` | 100 | Reference to a user, array of maps, timestamp |
| `fireup_live_events` | 120 | Subcollection: 3 under each user |

All values are synthetic, and emails use `example.com`. The script refuses to
run in CI, and it also refuses when an emulator host variable is set.

## Capture (operator, with Paperclip secrets)

```bash
# Secrets arrive via Paperclip — never paste them into comments or the repo.
export GOOGLE_APPLICATION_CREDENTIALS="$PAPERCLIP_ORACLE_FIRESTORE_SA_PATH"
# gcloud does not read GOOGLE_APPLICATION_CREDENTIALS for its own auth; point it
# at the same Paperclip key so export/cleanup use that identity.
# https://docs.cloud.google.com/sdk/docs/authenticate
export CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE="$PAPERCLIP_ORACLE_FIRESTORE_SA_PATH"
export FIREUP_LIVE_EXPORT_PROJECT=fireup-oracle-firestore   # or the capture project
bucket=gs://YOUR-CAPTURE-BUCKET
name="fireup-live-$(date -u +%Y%m%d)"

npm install --prefix tests/recorded-oracle --no-audit --no-fund
node tests/recorded-oracle/live-export-seed.mjs

gcloud firestore export "$bucket/$name" \
  --project="$FIREUP_LIVE_EXPORT_PROJECT" \
  --database='(default)' \
  --collection-ids=fireup_live_users,fireup_live_orders,fireup_live_events

gcloud storage cp -r "$bucket/$name" "$PAPERCLIP_TASK_SCRATCH_DIR/"

# Clean up the project and the bucket once the export is downloaded.
node tests/recorded-oracle/live-export-seed.mjs --delete
gcloud storage rm -r "$bucket/$name"
```

Keep the export in scratch space outside the repository. It holds document
payloads, and those never get committed, even synthetic ones.

## Validate

```bash
FIREUP_LIVE_EXPORT_POSTGRES_URL=postgresql://…/scratch \
  scripts/live-export-validate.sh "$PAPERCLIP_TASK_SCRATCH_DIR/$name"
```

The script checks that:

- `validate` reports the export valid, with zero corrupted records and zero
  checksum failures;
- `analyze` parses 260 documents across 3 collections with no parse errors,
  and writes a `CREATE TABLE` for each kind;
- `import` brings in every row it expected, with none failed;
- a direct `SELECT COUNT(*)` in PostgreSQL finds 40, 100 and 120 rows in the
  three kind tables. This last check counts rows in the database itself rather
  than trusting Fireup's own summary.

The import drops and recreates those tables, so point it only at a scratch
database. The output is counts and verdicts only, which makes it safe to paste
into the pull request that records the run. For a different dataset, set
`FIREUP_LIVE_EXPECT` to `kind=count` pairs.

## Recording a result

When the run passes, update the "What does not work yet" item in
`PROJECT_STATUS.md` and add a `CHANGELOG.md` entry with the export date and the
script's output. Don't include the bucket name, the project's credentials or any
export payload.
