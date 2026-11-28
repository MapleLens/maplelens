// Everything the relay reads and writes in D1 (schema: migrations/0001_init.sql). `now` is always passed in.

import { CHEAPEST_WINDOW_S, MIN_INSTALLS, figures } from "./figures.js";

export const WEEK_S = 7 * 24 * 3600;
export const RETENTION_S = 30 * 24 * 3600;
/** One POST a minute per install. */
export const POST_GAP_S = 60;
/** Installs a day from one address: a household, not a farm of made-up installs. */
export const INSTALLS_PER_ADDRESS = 4;
export const EQUIP_POINTS = 500;
/** A snapshot older than this (the cron missed a turn) is computed again on request. */
export const SNAPSHOT_STALE_S = 20 * 60;

const DAY_S = 24 * 3600;

/** Claims this install's minute: 0 when it may post, else the seconds until it may. */
export async function claimMinute(db, install, now) {
  const row = await db
    .prepare(
      `INSERT INTO installs (id, last) VALUES (?1, ?2)
       ON CONFLICT (id) DO UPDATE SET last = excluded.last WHERE installs.last <= ?2 - ${POST_GAP_S}
       RETURNING last`,
    )
    .bind(install, now)
    .first();
  if (row) return 0;
  const last = await db.prepare("SELECT last FROM installs WHERE id = ?1").bind(install).first("last");
  return Math.max(1, last + POST_GAP_S - now);
}

/** Whether this install may post from this address today (it is one of the first `INSTALLS_PER_ADDRESS`). */
export async function admitAddress(db, address, install, now) {
  const day = Math.floor(now / DAY_S);
  await db.prepare("INSERT OR IGNORE INTO salts (day, salt) VALUES (?1, ?2)").bind(day, randomHex(32)).run();
  const salt = await db.prepare("SELECT salt FROM salts WHERE day = ?1").bind(day).first("salt");
  const ip = await hmacHex(salt, address);
  const [, found] = await db.batch([
    db
      .prepare(
        `INSERT OR IGNORE INTO clients (day, ip, install)
         SELECT ?1, ?2, ?3 WHERE (SELECT COUNT(*) FROM clients WHERE day = ?1 AND ip = ?2) < ${INSTALLS_PER_ADDRESS}`,
      )
      .bind(day, ip, install),
    db.prepare("SELECT 1 AS ok FROM clients WHERE day = ?1 AND ip = ?2 AND install = ?3").bind(day, ip, install),
  ]);
  return found.results.length > 0;
}

/** Seconds until the next UTC day, when an address's installs start over. */
export function untilTomorrow(now) {
  return DAY_S - (now % DAY_S);
}

/**
 * Stores validated listings. A listing already stored for its hour (from any install) is not stored again: it only
 * turns sold, or takes a later `seen` (and its channel and room) once that is 10 minutes newer, so repeats cost no
 * write. The first reporter stays its install.
 */
export async function insertListings(db, install, listings) {
  if (!listings.length) return;
  const statement = db.prepare(
    `INSERT INTO listings (shop, item, price, qty, stats, hour, sold, channel, room, seen, install)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
     ON CONFLICT (shop, item, price, qty, stats, hour) DO UPDATE SET
       sold = max(listings.sold, excluded.sold),
       seen = max(listings.seen, excluded.seen),
       channel = CASE WHEN excluded.seen > listings.seen THEN excluded.channel ELSE listings.channel END,
       room = CASE WHEN excluded.seen > listings.seen THEN excluded.room ELSE listings.room END
     WHERE excluded.sold > listings.sold OR excluded.seen >= listings.seen + 600`,
  );
  await db.batch(
    listings.map(l =>
      statement.bind(l.shop, l.item, l.price, l.qty, l.stats, Math.floor(l.seen / 3600), l.sold, l.channel, l.room, l.seen, install),
    ),
  );
}

/** The `GET /v1/prices` answer as of `now`, from the last week's rows. */
export async function computePrices(db, now) {
  const since = Math.floor((now - WEEK_S) / 3600);
  // One row per offer: its first reporter (the earliest hour's), whether it was ever seen sold, when last seen.
  const { results: rows } = await db
    .prepare(
      `SELECT item, shop, price, qty, stats, MAX(sold) AS sold, MAX(seen) AS seen,
              MIN(printf('%012d', hour) || install) AS first
       FROM listings WHERE hour >= ?1 GROUP BY item, shop, price, qty, stats`,
    )
    .bind(since)
    .all();
  const offers = [];
  const soldKeys = new Set();
  for (const r of rows) {
    offers.push({ item: r.item, install: r.first.slice(12), price: r.price, sold: r.sold === 1, seen: r.seen });
    if (r.sold === 1) soldKeys.add(offerKey(r));
  }
  // The newest sighting of each unsold offer lately, with where it was (one MAX: SQLite takes the other columns from
  // that row).
  const { results: recent } = await db
    .prepare(
      `SELECT item, shop, price, qty, stats, channel, room, MAX(seen) AS seen
       FROM listings WHERE seen >= ?1 AND sold = 0 GROUP BY item, shop, price, qty, stats`,
    )
    .bind(now - CHEAPEST_WINDOW_S)
    .all();
  const cheap = recent.map(r => ({ ...r, key: offerKey(r) }));
  return { updated: now, items: figures(offers, cheap, soldKeys) };
}

/** Computes the prices and keeps them as the snapshot `GET /v1/prices` serves. Returns the JSON text. */
export async function refreshSnapshot(db, now) {
  const body = JSON.stringify(await computePrices(db, now));
  await db
    .prepare("INSERT INTO snapshot (id, at, body) VALUES (1, ?1, ?2) ON CONFLICT (id) DO UPDATE SET at = ?1, body = ?2")
    .bind(now, body)
    .run();
  return body;
}

/** The snapshot's JSON text, computed now when there is none or it is stale. */
export async function pricesText(db, now) {
  const row = await db.prepare("SELECT at, body FROM snapshot WHERE id = 1").first();
  if (row && row.at > now - SNAPSHOT_STALE_S) return row.body;
  return refreshSnapshot(db, now);
}

/** The equipment's last `EQUIP_POINTS` offers with stats (30 days), once `MIN_INSTALLS` installs have listed it. */
export async function equipPoints(db, item) {
  const installs = await db
    .prepare("SELECT COUNT(DISTINCT install) AS n FROM listings WHERE item = ?1 AND stats != ''")
    .bind(item)
    .first("n");
  if (installs < MIN_INSTALLS) return [];
  const { results } = await db
    .prepare(
      `SELECT stats, price, MAX(seen) AS seen FROM listings WHERE item = ?1 AND stats != ''
       GROUP BY shop, price, qty, stats ORDER BY seen DESC LIMIT ${EQUIP_POINTS}`,
    )
    .bind(item)
    .all();
  return results.map(r => ({ stats: JSON.parse(r.stats), price: r.price, seen: r.seen }));
}

/** The cron's clean-up: rows past retention, rate-limit rows of past days, old salts. */
export async function prune(db, now) {
  const day = Math.floor(now / DAY_S);
  await db.batch([
    db.prepare("DELETE FROM listings WHERE hour < ?1").bind(Math.floor((now - RETENTION_S) / 3600)),
    db.prepare("DELETE FROM installs WHERE last < ?1").bind(now - DAY_S),
    db.prepare("DELETE FROM clients WHERE day < ?1").bind(day),
    db.prepare("DELETE FROM salts WHERE day < ?1").bind(day),
  ]);
}

/** The install id as stored: never the id itself, so the database cannot be matched to an install's own files. */
export async function installHash(install) {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(install));
  return hex(new Uint8Array(digest).slice(0, 16));
}

function offerKey(r) {
  return `${r.item}|${r.shop}|${r.price}|${r.qty}|${r.stats}`;
}

async function hmacHex(keyHex, text) {
  const key = await crypto.subtle.importKey("raw", fromHex(keyHex), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return hex(new Uint8Array(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(text))).slice(0, 16));
}

function randomHex(bytes) {
  return hex(crypto.getRandomValues(new Uint8Array(bytes)));
}

function hex(bytes) {
  return [...bytes].map(b => b.toString(16).padStart(2, "0")).join("");
}

function fromHex(text) {
  return new Uint8Array(text.match(/../g).map(h => parseInt(h, 16)));
}
