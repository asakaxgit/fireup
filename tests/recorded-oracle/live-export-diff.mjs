#!/usr/bin/env node
// Compare the seeded dataset, read back from Firestore with batched reads,
// field by field against the rows `fireup import` wrote to PostgreSQL. See
// docs/local/LIVE_EXPORT_VALIDATION.md.
//
//   node live-export-diff.mjs POSTGRES_URL             # read the live project
//   node live-export-diff.mjs POSTGRES_URL --emulator  # read the emulator
//
// The live read uses the same credentials and refusals as
// live-export-seed.mjs. Reads go through getAll (BatchGetDocuments), so the
// whole dataset is a handful of requests, well inside the Spark read quota.
//
// Prints document, field and mismatch counts, and names the field of any
// mismatch, but never a value, so the output can go into a pull request.
//
// Needs psql on PATH (or PSQL set to its path).

import { execFileSync } from 'node:child_process'
import { isDeepStrictEqual } from 'node:util'
import { DocumentReference, Firestore, GeoPoint, Timestamp } from '@google-cloud/firestore'
import { allWrites, targetProject } from './live-export-seed.mjs'

// Columns `fireup import` adds to every kind table to hold the key.
const KEY_COLUMNS = new Set([
  'key_path',
  'key_namespace',
  'key_kind',
  'key_name',
  'key_id',
  'parent_key_path',
])

const READ_BATCH = 100

const readRows = (postgresUrl, kind) => {
  const sql = `SELECT row_to_json(t) FROM "${kind.replaceAll('"', '""')}" t`
  const out = execFileSync(process.env.PSQL || 'psql', [postgresUrl, '-XAtq', '-v', 'ON_ERROR_STOP=1', '-c', sql], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  })
  return out.split('\n').filter(Boolean).map((line) => JSON.parse(line))
}

// Bring a Firestore value and its PostgreSQL column into one comparable shape.
// The column types are the ones the importer chooses: timestamptz, point
// (longitude, latitude), bytea, text for a reference, jsonb for arrays, maps
// and kinds that mix types.
const fromFirestore = (value) => {
  if (value instanceof Timestamp) return { timestampMicros: value.seconds * 1e6 + Math.floor(value.nanoseconds / 1e3) }
  if (value instanceof GeoPoint) return { geo: [value.longitude, value.latitude] }
  if (Buffer.isBuffer(value)) return { bytes: value.toString('hex') }
  if (value instanceof DocumentReference) return value.path
  if (Array.isArray(value)) return value.map(fromFirestore)
  if (value !== null && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([key, inner]) => [key, fromFirestore(inner)]))
  }
  return value
}

const fromPostgres = (value, like) => {
  if (value === null) return null
  if (like instanceof Timestamp) {
    // row_to_json keeps microseconds; Date.parse would drop them.
    const match = /^(.*?)(?:\.(\d+))?([+-]\d\d(?::\d\d)?|Z)$/.exec(value)
    const fraction = (match?.[2] ?? '').padEnd(6, '0').slice(0, 6)
    return { timestampMicros: Date.parse(`${match[1]}${match[3]}`) * 1e3 + Number(fraction) }
  }
  if (like instanceof GeoPoint) {
    const [x, y] = value.slice(1, -1).split(',').map(Number)
    return { geo: [x, y] }
  }
  if (Buffer.isBuffer(like)) return { bytes: value.replace(/^\\x/, '') }
  return value
}

const main = async () => {
  const postgresUrl = process.argv[2]
  if (!postgresUrl || postgresUrl.startsWith('--')) {
    throw new Error('usage: live-export-diff.mjs POSTGRES_URL [--emulator]')
  }
  const projectId = targetProject(process.argv.includes('--emulator'))
  const db = new Firestore({ projectId })
  const refs = allWrites(db).map(([ref]) => ref)

  const snapshots = []
  for (let start = 0; start < refs.length; start += READ_BATCH) {
    snapshots.push(...(await db.getAll(...refs.slice(start, start + READ_BATCH))))
  }

  const kinds = [...new Set(refs.map((ref) => ref.parent.id))]
  const rowsByPath = new Map()
  for (const kind of kinds) {
    for (const row of readRows(postgresUrl, kind)) rowsByPath.set(row.key_path, row)
  }

  const mismatches = []
  let fields = 0
  let missingDocuments = 0
  for (const snapshot of snapshots) {
    const kind = snapshot.ref.parent.id
    const row = rowsByPath.get(snapshot.ref.path)
    rowsByPath.delete(snapshot.ref.path)
    if (!snapshot.exists || !row) {
      missingDocuments++
      mismatches.push(`${kind}: ${snapshot.exists ? 'no row' : 'not in Firestore'} for one document`)
      continue
    }
    const data = snapshot.data()
    for (const [field, value] of Object.entries(data)) {
      fields++
      if (!(field in row)) {
        mismatches.push(`${kind}.${field}: no column`)
      } else if (!isDeepStrictEqual(fromFirestore(value), fromPostgres(row[field], value))) {
        mismatches.push(`${kind}.${field}: value differs`)
      }
    }
    // A column the document has no field for must stay NULL for that row.
    for (const [column, value] of Object.entries(row)) {
      if (!KEY_COLUMNS.has(column) && !(column in data) && value !== null) {
        mismatches.push(`${kind}.${column}: value without a source field`)
      }
    }
  }
  const extraRows = rowsByPath.size

  console.log(`source: ${process.argv.includes('--emulator') ? 'emulator' : 'live'} project, ${snapshots.length} documents read`)
  console.log(`compared: ${fields} fields across ${snapshots.length - missingDocuments} documents in ${kinds.length} kinds`)
  console.log(`rows without a source document: ${extraRows}`)
  const counted = new Map()
  for (const mismatch of mismatches) counted.set(mismatch, (counted.get(mismatch) ?? 0) + 1)
  for (const [mismatch, count] of counted) console.log(`  FAIL  ${mismatch} (${count})`)
  if (mismatches.length > 0 || extraRows > 0) {
    console.log(`diff FAILED: ${mismatches.length} mismatch(es), ${extraRows} extra row(s)`)
    process.exit(1)
  }
  console.log('diff passed: every field matches its PostgreSQL column')
}

main().catch((error) => {
  console.error(error.message)
  process.exit(1)
})
