#!/usr/bin/env bash
#
# Run `fireup validate`, `analyze` and `import` over a live managed export and
# assert the counts the seeded dataset must reproduce. The capture steps and
# why the counts are what they are: docs/local/LIVE_EXPORT_VALIDATION.md.
#
# Usage:
#   FIREUP_LIVE_EXPORT_POSTGRES_URL=postgresql://… \
#     scripts/live-export-validate.sh /path/to/downloaded/export-folder
#
# Environment:
#   FIREUP_LIVE_EXPORT_POSTGRES_URL  Required. `import` DROPS AND RECREATES the
#                                    seeded tables here: point it only at a
#                                    scratch database you own.
#   FIREUP_LIVE_EXPECT               Expected documents per kind, as
#                                    kind=count pairs. Defaults to the dataset
#                                    tests/recorded-oracle/live-export-seed.mjs
#                                    writes.
#
# Prints counts and verdicts only — never document contents — so the output
# can be pasted into a pull request as evidence.
#
# Needs: cargo, psql.

set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
fireup="$target_dir/debug/fireup"

export_tree="${1:?usage: $0 EXPORT_FOLDER}"
postgres_url="${FIREUP_LIVE_EXPORT_POSTGRES_URL:?set FIREUP_LIVE_EXPORT_POSTGRES_URL to a scratch database}"
expect="${FIREUP_LIVE_EXPECT:-fireup_live_users=40 fireup_live_orders=100 fireup_live_events=120}"

work="$(mktemp -d -t fireup-live-export.XXXXXX)"
trap 'rm -rf "$work"' EXIT

failures=0
check() {
  local label="$1" actual="$2" expected="$3"
  if [[ "$actual" == "$expected" ]]; then
    echo "  ok    $label: $actual"
  else
    echo "  FAIL  $label: got $actual, expected $expected"
    failures=$((failures + 1))
  fi
}

# The tracing crate colours its output even when redirected.
strip_ansi() {
  sed -E $'s/\033\\[[0-9;]*m//g'
}

# Double embedded quotes the same way the importer and DDL generator do.
sql_quote_ident() {
  local raw="$1"
  printf '"%s"' "${raw//\"/\"\"}"
}

expected_documents=0
expected_kinds=0
for pair in $expect; do
  expected_documents=$((expected_documents + ${pair#*=}))
  expected_kinds=$((expected_kinds + 1))
done

if [[ ! -d "$export_tree" ]]; then
  echo "export folder not found: $export_tree" >&2
  exit 1
fi
if ! ls "$export_tree"/*.overall_export_metadata >/dev/null 2>&1; then
  echo "no .overall_export_metadata in $export_tree — pass the export's own folder" >&2
  exit 1
fi
command -v psql >/dev/null || { echo "psql is required" >&2; exit 1; }

echo "==> cargo build --bin fireup"
# Quiet: the crate's existing warnings would bury the evidence. The build log
# is printed if it fails.
if ! cargo build --bin fireup --manifest-path "$repo_root/Cargo.toml" >"$work/build.log" 2>&1; then
  cat "$work/build.log" >&2
  exit 1
fi

echo
echo "==> fireup validate"
"$fireup" --log-level error validate -b "$export_tree" --format json >"$work/validate.json"
check "validate is_valid" \
  "$(grep -Eo '"is_valid": *(true|false)' "$work/validate.json" | grep -Eo 'true|false')" true
check "validate corrupted_records" \
  "$(grep -Eo '"corrupted_records": *[0-9]+' "$work/validate.json" | grep -Eo '[0-9]+$')" 0
check "validate checksum_failures" \
  "$(grep -Eo '"checksum_failures": *[0-9]+' "$work/validate.json" | grep -Eo '[0-9]+$')" 0

echo
echo "==> fireup analyze"
"$fireup" analyze -b "$export_tree" -o "$work/schema.sql" | strip_ansi >"$work/analyze.log"
parsed="$(grep -Eo 'Parsing complete: [0-9]+ documents, [0-9]+ collections, [0-9]+ errors' "$work/analyze.log" || true)"
check "analyze documents" "$(awk '{print $3}' <<<"$parsed")" "$expected_documents"
check "analyze collections" "$(awk '{print $5}' <<<"$parsed")" "$expected_kinds"
check "analyze parse errors" "$(awk '{print $7}' <<<"$parsed")" 0
for pair in $expect; do
  kind="${pair%%=*}"
  quoted="$(sql_quote_ident "$kind")"
  # Fixed-string match on the full quoted identifier, including the '(' that
  # ends the CREATE TABLE name, so kinds with regex metacharacters stay literal.
  check "analyze DDL creates $quoted" \
    "$(grep -cF "CREATE TABLE IF NOT EXISTS ${quoted} (" "$work/schema.sql" || true)" 1
done

echo
echo "==> fireup import"
# Keep stderr private: PostgreSQL DETAIL lines can include row values, and the
# harness output is meant to be safe to paste into a pull request.
set +e
"$fireup" import -b "$export_tree" -p "$postgres_url" --drop-existing \
  >"$work/import.out" 2>"$work/import.err"
import_rc=$?
set -e
strip_ansi <"$work/import.out" >"$work/import.log"
check "import exit status" "$import_rc" 0
summary="$(grep -Eo '[0-9]+/[0-9]+ records imported, [0-9]+ failed' "$work/import.log" | tail -n 1 || true)"
if [[ -z "$summary" ]]; then
  check "import summary line" missing present
else
  check "import records imported" "${summary%%/*}" "$(sed -E 's#^[0-9]+/([0-9]+).*#\1#' <<<"$summary")"
  check "import records failed" "$(grep -Eo '[0-9]+ failed' <<<"$summary" | grep -Eo '[0-9]+')" 0
fi

# Count rows in PostgreSQL itself rather than trusting fireup's own summary.
for pair in $expect; do
  kind="${pair%%=*}"
  quoted="$(sql_quote_ident "$kind")"
  rows="$(psql "$postgres_url" -XAtq -v ON_ERROR_STOP=1 -c "SELECT COUNT(*) FROM ${quoted}")"
  check "postgres rows in $quoted" "$rows" "${pair#*=}"
done

echo
if (( failures > 0 )); then
  echo "live export validation FAILED: $failures check(s)"
  exit 1
fi
echo "live export validation passed: $expected_documents documents across $expected_kinds kinds"
