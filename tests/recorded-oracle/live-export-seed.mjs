#!/usr/bin/env node
// Seed (or delete) the synthetic dataset a live managed export is captured
// from. See docs/local/LIVE_EXPORT_VALIDATION.md.
//
// The dataset is deterministic, so the counts the export must reproduce are
// known before the export runs: scripts/live-export-validate.sh asserts them.
//
//   node live-export-seed.mjs           # write the dataset
//   node live-export-seed.mjs --delete  # remove it after the export
//
// Credentials come only from the environment (Paperclip secrets). This never
// runs in CI, and it refuses emulator hosts: an emulator export is not a live
// export.

import { Firestore, GeoPoint, Timestamp } from '@google-cloud/firestore'

const USERS = 'fireup_live_users'
const ORDERS = 'fireup_live_orders'
const EVENTS = 'fireup_live_events'

const USER_COUNT = 40
const ORDER_COUNT = 100
const EVENTS_PER_USER = 3

const expectedCounts = {
  [USERS]: USER_COUNT,
  [ORDERS]: ORDER_COUNT,
  [EVENTS]: USER_COUNT * EVENTS_PER_USER,
}

const requireProductionTarget = () => {
  if (process.env.CI || process.env.GITHUB_ACTIONS) {
    throw new Error('live-export-seed.mjs refuses to run in CI.')
  }
  for (const name of ['FIRESTORE_EMULATOR_HOST', 'DATASTORE_EMULATOR_HOST']) {
    if (process.env[name]) {
      throw new Error(`${name} is set; a live export cannot be captured from an emulator.`)
    }
  }
  if (!process.env.GOOGLE_APPLICATION_CREDENTIALS) {
    throw new Error('GOOGLE_APPLICATION_CREDENTIALS is required (Paperclip secret path).')
  }
  return process.env.FIREUP_LIVE_EXPORT_PROJECT || 'fireup-oracle-firestore'
}

// One value of every Firestore type the export encodes differently, so the
// parser sees each on the live wire format. Values are synthetic.
const userDoc = (i) => ({
  name: `user-${i}`,
  email: `user-${i}@example.com`,
  age: 20 + (i % 50),
  score: i + 0.5,
  active: i % 2 === 0,
  nickname: i % 5 === 0 ? null : `nick-${i}`,
  createdAt: Timestamp.fromMillis(Date.UTC(2026, 0, 1) + i * 60_000),
  home: new GeoPoint(35 + i / 100, 139 + i / 100),
  tags: ['alpha', `t${i % 4}`],
  address: { city: `city-${i % 7}`, zip: String(10000 + i) },
  avatar: Buffer.from([0x89, 0x50, 0x4e, 0x47, i % 256]),
})

const orderDoc = (i, db) => ({
  total: i * 3.25,
  quantity: i % 9,
  placedAt: Timestamp.fromMillis(Date.UTC(2026, 1, 1) + i * 3_600_000),
  customer: db.collection(USERS).doc(`u${i % USER_COUNT}`),
  items: [
    { sku: `sku-${i}`, qty: 1 },
    { sku: `sku-${i + 1}`, qty: 2 },
  ],
})

const eventDoc = (user, j) => ({
  kind: ['login', 'view', 'logout'][j % 3],
  at: Timestamp.fromMillis(Date.UTC(2026, 2, 1) + user * 1000 + j),
})

// Every write as [ref, data], in batches under the 500-write limit.
const allWrites = (db) => {
  const writes = []
  for (let i = 0; i < USER_COUNT; i++) {
    const user = db.collection(USERS).doc(`u${i}`)
    writes.push([user, userDoc(i)])
    for (let j = 0; j < EVENTS_PER_USER; j++) {
      writes.push([user.collection(EVENTS).doc(`e${j}`), eventDoc(i, j)])
    }
  }
  for (let i = 0; i < ORDER_COUNT; i++) {
    writes.push([db.collection(ORDERS).doc(`o${i}`), orderDoc(i, db)])
  }
  return writes
}

const commitInBatches = async (db, writes, apply) => {
  for (let start = 0; start < writes.length; start += 400) {
    const batch = db.batch()
    for (const write of writes.slice(start, start + 400)) apply(batch, write)
    await batch.commit()
  }
}

const main = async () => {
  const projectId = requireProductionTarget()
  const db = new Firestore({ projectId })
  const writes = allWrites(db)

  if (process.argv.includes('--delete')) {
    await commitInBatches(db, writes, (batch, [ref]) => batch.delete(ref))
    console.error(`deleted ${writes.length} documents from ${projectId}`)
    return
  }

  await commitInBatches(db, writes, (batch, [ref, data]) => batch.set(ref, data))
  console.error(`wrote ${writes.length} documents to ${projectId}`)
  // Counts only — safe to paste into evidence.
  console.log(JSON.stringify(expectedCounts))
}

main().catch((error) => {
  console.error(error.message)
  process.exit(1)
})
