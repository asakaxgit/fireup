# Release checklist

How a Fireup release candidate is cut, and what has to be true before the
first non-candidate release. Work through it top to bottom, and record each
item's evidence in the release pull request.

**Status:** no release has been cut yet. Fireup is **not production ready**:
it has not round-tripped a live GCP-captured export. See
[`PROJECT_STATUS.md`](../PROJECT_STATUS.md) and
[`docs/local/LIVE_EXPORT_VALIDATION.md`](local/LIVE_EXPORT_VALIDATION.md).

## Version plan

| Release | Version | Where it ships | Gate |
| --- | --- | --- | --- |
| Candidates | `0.1.0-rc.N` | Git tag `v0.1.0-rc.N`, GitHub pre-release. **Not** published to crates.io. | Everything below except the live export. |
| First release | `0.1.0` | Git tag `v0.1.0`, GitHub release, crates.io `fireup` | Everything below, **including** a passing live export. |

- `Cargo.toml` stays at `0.1.0` on `main` between releases. A candidate bumps it
  to `0.1.0-rc.N` in its release pull request, and a follow-up pull request
  restores `0.1.0` once the tag exists (item 5).
- crates.io holds a `0.0.0` name reservation. The first real publish is `0.1.0`
  and has the prerequisites in [`PACKAGING.md`](PACKAGING.md): add
  `repository` and `readme` to `Cargo.toml`, and confirm the published tarball
  builds on its own (`cargo publish --dry-run`).
- `packages/fireup-admin` is `"private": true` and is not published. It ships as
  `@fireup/admin` once the `@fireup` npm scope is confirmed ours; see
  [`PACKAGING.md`](PACKAGING.md#open).
- Version numbers follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
  While the version is `0.x`, a breaking change bumps the minor version.

## Checklist

### 1. Live-export validation

- [ ] A managed export captured from a real Firestore database passes
      `scripts/live-export-validate.sh`. Follow
      [`LIVE_EXPORT_VALIDATION.md`](local/LIVE_EXPORT_VALIDATION.md).
- [ ] The script's output (counts and verdicts only) is pasted into the release
      pull request. Bucket names, credentials and export payloads stay out.
- [ ] `PROJECT_STATUS.md` moves the live export out of "What does not work yet".

This is the only item a candidate may skip. If it is skipped, the candidate's
release notes must say that Fireup is not production ready and why. Do not
describe any release as production ready until this item passes.

### 2. CI green

The release commit has to be green on every workflow, not only the required
check:

- [ ] `CI`: build and test, `cargo deny`, the PostgreSQL store and pushdown
      suites, **fidelity smoke gate (official SDKs)** (the required check on
      `main`), and the `fireup-admin` wrapper.
- [ ] `Integration Tests`, `Coverage` (at or above `FIREUP_COVERAGE_MIN`),
      `fireup local — Firestore, Datastore, Auth`, and `actionlint`.
- [ ] `cargo deny --locked check` has no new accepted-advisory exceptions in
      `deny.toml` since the last release, or each one is explained in the
      release notes.

### 3. CHANGELOG cut

- [ ] Rename `## [Unreleased]` in `CHANGELOG.md` to
      `## [<version>] - YYYY-MM-DD`, using the version being released
      (`0.1.0-rc.N` or `0.1.0`), and start a new, empty `## [Unreleased]`
      above it.
- [ ] Every entry names its pull request (`#123`). Internal tracker ids do not
      belong here; `tests/public_repo_hygiene_tests.rs` rejects them.
- [ ] Known gaps (live export, multi-shard scale) are listed under the
      version, not only in `PROJECT_STATUS.md`.

### 4. Crate and version bump

- [ ] Set `version` in `Cargo.toml` and run `cargo build` (without
      `--locked`) so `Cargo.lock` follows. Then run `cargo build --locked` to
      confirm both files agree, and commit both.
- [ ] Set the same version in `#[command(version = "…")]` in `src/main.rs`,
      which is a literal and does not follow `Cargo.toml`. Then check that
      `fireup --version` prints it.
- [ ] Update the version and "Last Updated" lines in `PROJECT_STATUS.md`.
- [ ] `docs/licenses/FIREBASE_GCP_LOCAL.md` is current: every
      Google/Firebase dependency and proto pin in the release is in the ledger.
- [ ] First release only: the crates.io prerequisites in the version plan above.

### 5. GitHub release notes

- [ ] Tag the merged release commit `v<version>` and create the GitHub
      release from it. Mark candidates as pre-releases.
- [ ] Candidates only: after tagging, open a pull request that puts
      `Cargo.toml`, `Cargo.lock`, `src/main.rs` and `PROJECT_STATUS.md` back
      to `0.1.0`. The tag keeps pointing at the candidate commit.
- [ ] The notes are the version's CHANGELOG section, plus:
  - install instructions (`cargo install --git … --tag v<version>` for
    candidates, `cargo install fireup` from `0.1.0`);
  - the not-production-ready statement while item 1 is open;
  - the non-goals below;
  - the line "Fireup is not affiliated with or endorsed by Google or Firebase."
- [ ] Print the domain as `fire-up.dev`, with the hyphen. `fireup.dev` belongs
      to someone else.

### 6. What remains cloud-only

The open-source release is this repository and nothing else. It must build,
test and run without anything from the private cloud repository.

- [ ] Confirm nothing in the release depends on `saks-industries/fireup-cloud`,
      which is private and holds the hosted service, the `fire-up.dev` site and
      the brand assets.
- [ ] Release notes describe only what this repository ships. Hosted features
      are announced from fireup-cloud, not here.

## Non-goals

These are out of scope by design. Release notes should say so, so that nobody
reads their absence as a gap:

- **No SQL query engine.** Fireup does not parse or plan SQL. Query imported
  and local-plane data with PostgreSQL itself. See
  [ADR 001](decisions/001-no-sql-query-engine.md).
- **No cloud SaaS in this repository.** The hosted service lives in the
  private fireup-cloud repository. The open-source release is the CLI,
  migrator and local data plane.
- **Not an official Firebase or Google product,** and not a replacement for the
  Firebase Emulator Suite.
