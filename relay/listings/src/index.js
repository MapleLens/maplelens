// MapleLens shared listings: a Cloudflare Worker that collects the shop listings MapleLens players see on their own
// screens and serves price figures made from them. No accounts and no names: an install is a random id, a shop a
// client-side hash, and an address is used only to rate-limit, hashed with a salt that is deleted the next day.
//
//   POST /v1/listings   {v, install, listings: [...]}   -> {accepted, dropped}     (validate.js)
//   GET  /v1/prices     the week's figures per item, from a snapshot the cron makes every 10 minutes (figures.js)
//   GET  /v1/equip/<id> the last 500 offers of one equipment with their stats
//
// Storage is D1 (store.js, migrations/). See README.md for limits, the abuse model, retention and deploying.

import * as store from "./store.js";
import { MAX_BODY_BYTES, envelope, equipId, listing } from "./validate.js";

/** Edge cache for the GET answers: the snapshot changes every 10 minutes. */
const CACHE_S = 600;
const RETRY_S = 10;

export default {
  async fetch(request, env, ctx) {
    const now = Math.floor(Date.now() / 1000);
    return handle(request, env, ctx, now);
  },
  async scheduled(_event, env, ctx) {
    const now = Math.floor(Date.now() / 1000);
    ctx.waitUntil(cron(env, now));
  },
};

/** The cron trigger's work: a new snapshot, then the clean-up. */
export async function cron(env, now) {
  await store.refreshSnapshot(env.DB, now);
  await store.prune(env.DB, now);
}

/** A request, at `now` (unix seconds): the clock is passed in for the tests. */
export async function handle(request, env, ctx, now) {
  const origin = request.headers.get("Origin") || "";
  const cors = corsHeaders(origin, env);
  if (request.method === "OPTIONS") return new Response(null, { status: cors["Access-Control-Allow-Origin"] ? 204 : 403, headers: cors });
  const reply = (status, json, extra = {}) =>
    new Response(JSON.stringify(json), {
      status,
      headers: { ...cors, "Content-Type": "application/json", "Cache-Control": "no-store", ...extra },
    });
  // Another site's page must not post from its visitors' browsers (a text/plain POST needs no preflight); the
  // Windows app sends no Origin.
  if (origin && !cors["Access-Control-Allow-Origin"]) return reply(403, { error: "origin" });

  const path = new URL(request.url).pathname;
  const address = request.headers.get("CF-Connecting-IP") || "unknown";
  if (request.method === "GET" && (path === "/v1/prices" || path.startsWith("/v1/equip/"))) {
    if (!(await allowed(env.READ_LIMIT, address))) return slowDown(reply, RETRY_S);
    return cachedGet(request, env, ctx, now, path, cors);
  }
  if (request.method !== "POST" || path !== "/v1/listings") return reply(404, { error: "route" });

  // Before the body is read: junk must not cost a database request.
  if (!(await allowed(env.POST_LIMIT, address))) return slowDown(reply, RETRY_S);
  const body = await readJson(request, MAX_BODY_BYTES);
  if (body === "too big") return reply(413, { error: "too big" });
  const report = envelope(body);
  if (report.error) return reply(400, { error: report.error });

  const install = await store.installHash(report.install);
  if (!(await store.admitAddress(env.DB, address, install, now))) {
    return slowDown(reply, store.untilTomorrow(now), "installs");
  }
  const wait = await store.claimMinute(env.DB, install, now);
  if (wait) return slowDown(reply, wait);

  const kept = new Map();
  let valid = 0;
  for (const raw of report.listings) {
    const l = listing(raw, now);
    if (!l) continue;
    valid++;
    // The same listing twice in one report is one row (a batch must not upsert one key twice).
    const key = `${l.shop}|${l.item}|${l.price}|${l.qty}|${l.stats}|${Math.floor(l.seen / 3600)}`;
    const before = kept.get(key);
    if (!before || l.seen > before.seen || l.sold > before.sold) kept.set(key, { ...l, sold: Math.max(l.sold, before?.sold ?? 0) });
  }
  await store.insertListings(env.DB, install, [...kept.values()]);
  return reply(200, { accepted: valid, dropped: report.listings.length - valid });
}

/** The GET routes, through the edge cache. The cached copy has no CORS headers: they are the asker's. */
async function cachedGet(request, env, ctx, now, path, cors) {
  const cache = globalThis.caches?.default;
  const key = new Request(new URL(path, request.url).href, { method: "GET" });
  let response = cache && (await cache.match(key));
  if (!response) {
    const text = await getText(env, now, path);
    if (text === null) return json(404, { error: "item" }, cors);
    response = new Response(text, {
      headers: { "Content-Type": "application/json", "Cache-Control": `public, max-age=${CACHE_S}` },
    });
    if (cache) ctx?.waitUntil?.(cache.put(key, response.clone()));
  }
  const out = new Response(response.body, response);
  for (const [name, value] of Object.entries(cors)) out.headers.set(name, value);
  return out;
}

async function getText(env, now, path) {
  if (path === "/v1/prices") return store.pricesText(env.DB, now);
  const item = equipId(path.slice("/v1/equip/".length));
  if (item === null) return null;
  return JSON.stringify({ points: await store.equipPoints(env.DB, item) });
}

function json(status, value, cors) {
  return new Response(JSON.stringify(value), {
    status,
    headers: { ...cors, "Content-Type": "application/json", "Cache-Control": "no-store" },
  });
}

/** The JSON body, "too big" past `limit` bytes, or null when it is missing or not JSON. */
async function readJson(request, limit) {
  if (Number(request.headers.get("Content-Length") || 0) > limit) return "too big";
  if (!request.body) return null;
  // Read in chunks and stop at the limit: a body without Content-Length must not be taken in whole first.
  const reader = request.body.getReader();
  const chunks = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > limit) {
      await reader.cancel();
      return "too big";
    }
    chunks.push(value);
  }
  const raw = new Uint8Array(size);
  let at = 0;
  for (const chunk of chunks) {
    raw.set(chunk, at);
    at += chunk.byteLength;
  }
  try {
    return JSON.parse(new TextDecoder().decode(raw));
  } catch {
    return null;
  }
}

async function allowed(limiter, key) {
  return !limiter || (await limiter.limit({ key })).success;
}

function slowDown(reply, seconds, error = "slow down") {
  return reply(429, { error, retry_after: seconds }, { "Retry-After": String(seconds) });
}

function corsHeaders(origin, env) {
  const allowedOrigins = (env.ALLOWED_ORIGINS || "").split(",").map(o => o.trim()).filter(Boolean);
  return allowedOrigins.includes(origin)
    ? {
        "Access-Control-Allow-Origin": origin,
        "Access-Control-Allow-Methods": "GET, POST",
        "Access-Control-Allow-Headers": "Content-Type",
        "Access-Control-Expose-Headers": "Retry-After",
        "Access-Control-Max-Age": "86400",
        Vary: "Origin",
      }
    : { Vary: "Origin" };
}
