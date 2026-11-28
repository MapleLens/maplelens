// What a report may say. Everything a client sends is checked here; a listing that fails any check is dropped (and
// counted), the rest of its request still counts. Nothing here touches storage.

/** The protocol version this relay speaks. */
export const VERSION = 1;
export const MAX_LISTINGS = 200;
export const MAX_BODY_BYTES = 64 * 1024;
/** A report is of what the player saw lately: older than a day it is not news, and the hourly dedupe needs `seen`. */
export const MAX_AGE_S = 24 * 3600;
/** Clocks drift: a `seen` this far ahead is taken as now, further is refused. */
export const MAX_SKEW_S = 5 * 60;

/** The game's item ids (equipment 1xxxxxx, use 2, set-up 3, etc 4, cash 5). */
const ITEM_MIN = 1_000_000;
const ITEM_MAX = 5_999_999;
const EQUIP_MAX = 1_999_999;
/** The game's meso cap: no single item can be priced above it. */
const PRICE_MAX = 2_147_483_647;
/** Stacks go to a few thousand (arrows, stars); a shop slot cannot hold more than a short's worth. */
const QTY_MAX = 32_767;
const CHANNEL_MAX = 40;
const ROOM_MAX = 99;
/** The stats an equipment's tooltip shows. Keys outside this list drop the listing: the database stays readable. */
export const STAT_KEYS = [
  "STR", "DEX", "INT", "LUK", "HP", "MP", "WATK", "MATK", "WDEF", "MDEF", "ACC", "AVOID", "SPEED", "JUMP", "SLOTS",
  "HANDS",
];
const STAT_MIN = -999;
const STAT_MAX = 9999;

const INSTALL = /^[0-9a-f]{32}$/;
const SHOP = /^[0-9a-f]{16}$/;
const ENVELOPE_KEYS = new Set(["v", "install", "listings"]);
const LISTING_KEYS = new Set(["item", "price", "qty", "sold", "channel", "room", "shop", "seen", "stats"]);

/** The request around the listings: `{install, listings}`, or `{error}` (the whole request is refused). */
export function envelope(body) {
  if (!body || typeof body !== "object" || Array.isArray(body)) return { error: "body" };
  if (Object.keys(body).some(k => !ENVELOPE_KEYS.has(k))) return { error: "body" };
  if (body.v !== VERSION) return { error: "version" };
  if (typeof body.install !== "string" || !INSTALL.test(body.install)) return { error: "install" };
  if (!Array.isArray(body.listings)) return { error: "listings" };
  if (body.listings.length > MAX_LISTINGS) return { error: "too many listings" };
  return { install: body.install, listings: body.listings };
}

/** One listing as stored (`sold` 0/1, `stats` canonical JSON or ""), or null when any field is wrong. */
export function listing(raw, now) {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const keys = Object.keys(raw);
  if (keys.some(k => !LISTING_KEYS.has(k)) || [...LISTING_KEYS].some(k => !(k in raw))) return null;
  const { item, price, qty, sold, channel, room, shop, seen } = raw;
  if (!int(item, ITEM_MIN, ITEM_MAX) || !int(price, 1, PRICE_MAX) || !int(qty, 1, QTY_MAX)) return null;
  if (typeof sold !== "boolean") return null;
  if (channel !== null && !int(channel, 1, CHANNEL_MAX)) return null;
  if (room !== null && !int(room, 1, ROOM_MAX)) return null;
  if (typeof shop !== "string" || !SHOP.test(shop)) return null;
  if (!int(seen, now - MAX_AGE_S, now + MAX_SKEW_S)) return null;
  const stats = statsText(raw.stats, item);
  if (stats === null) return null;
  return { item, price, qty, sold: sold ? 1 : 0, channel, room, shop, seen: Math.min(seen, now), stats };
}

/** Stats as canonical JSON (keys in `STAT_KEYS` order, so the same equipment always reads the same), "" for none,
 *  null when they are wrong. Only equipment has stats. */
function statsText(stats, item) {
  if (stats === null) return "";
  if (!stats || typeof stats !== "object" || Array.isArray(stats) || item > EQUIP_MAX) return null;
  const keys = Object.keys(stats);
  if (!keys.length || keys.some(k => !STAT_KEYS.includes(k))) return null;
  if (keys.some(k => !int(stats[k], STAT_MIN, STAT_MAX))) return null;
  const ordered = {};
  for (const k of STAT_KEYS) if (k in stats) ordered[k] = stats[k];
  return JSON.stringify(ordered);
}

/** An equipment id for `/v1/equip/<id>`, or null. */
export function equipId(text) {
  if (!/^[1-9][0-9]{6}$/.test(text)) return null;
  const id = Number(text);
  return id >= ITEM_MIN && id <= EQUIP_MAX ? id : null;
}

function int(value, min, max) {
  return Number.isSafeInteger(value) && value >= min && value <= max;
}
