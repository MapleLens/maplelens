// npm test — the Worker's routes against a real SQLite with the migrations applied (d1.mjs): posting, rate limits,
// dedupe across installs and hours, the figures served, retention, and what a stranger's page can do.
import assert from "node:assert/strict";
import test from "node:test";

import { cron, handle } from "../src/index.js";
import { database } from "./d1.mjs";

const SITE = "https://maplelens.github.io";
const NOW = 1_800_000_000;
const HOUR = 3600;

const install = n => n.toString(16).padStart(32, "0");
const shop = n => n.toString(16).padStart(16, "0");
const listing = (fields = {}) => ({
  item: 4004000,
  price: 12000,
  qty: 100,
  sold: false,
  channel: 3,
  room: 7,
  shop: shop(1),
  seen: NOW - 60,
  stats: null,
  ...fields,
});

function relay() {
  return { DB: database(), ALLOWED_ORIGINS: SITE };
}

/** Each test address is new, so the per-address install limit only bites where a test means it to. */
let addresses = 0;
function post(env, body, { now = NOW, origin, address = `10.0.${addresses >> 8}.${addresses++ & 255}`, raw } = {}) {
  const headers = { "Content-Type": "application/json", "CF-Connecting-IP": address };
  if (origin) headers.Origin = origin;
  const request = new Request("https://listings.maple.observer/v1/listings", {
    method: "POST",
    headers,
    body: raw ?? JSON.stringify(body),
  });
  return handle(request, env, undefined, now);
}

function get(env, path, { now = NOW, origin } = {}) {
  const headers = { "CF-Connecting-IP": "10.9.9.9" };
  if (origin) headers.Origin = origin;
  return handle(new Request(`https://listings.maple.observer${path}`, { headers }), env, undefined, now);
}

const report = (n, listings) => ({ v: 1, install: install(n), listings });

test("a report is stored, and bad listings are dropped and counted", async () => {
  const env = relay();
  const response = await post(env, report(1, [listing(), listing({ price: 0 }), listing({ shop: "ShopOwner" }), listing({ item: 4004001 })]));
  assert.equal(response.status, 200);
  assert.deepEqual(await response.json(), { accepted: 2, dropped: 2 });
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 2);
});

test("nothing stored names an install, a player or an address", async () => {
  const env = relay();
  await post(env, report(7, [listing()]), { address: "203.0.113.77" });
  const everything = ["listings", "installs", "clients", "salts", "snapshot"]
    .map(t => JSON.stringify(env.DB.rows(`SELECT * FROM ${t}`)))
    .join("\n");
  assert.ok(!everything.includes(install(7)), "the install id is stored hashed");
  assert.ok(!everything.includes("203.0.113.77"), "the address is never stored");
});

test("the whole request is refused for a bad envelope, a big body or JSON that is not", async () => {
  const env = relay();
  assert.equal((await post(env, { v: 2, install: install(1), listings: [] })).status, 400);
  assert.equal((await post(env, { v: 1, install: "x", listings: [] })).status, 400);
  assert.equal((await post(env, report(1, Array(201).fill(listing())))).status, 400);
  assert.equal((await post(env, null, { raw: "{not json" })).status, 400);
  assert.equal((await post(env, null, { raw: `{"v":1,"pad":"${"x".repeat(70 * 1024)}"}` })).status, 413);
  assert.equal(env.DB.rows("SELECT * FROM installs").length, 0, "refused before any rate-limit write");
});

test("one POST a minute per install, with Retry-After", async () => {
  const env = relay();
  assert.equal((await post(env, report(1, [listing()]))).status, 200);
  const again = await post(env, report(1, [listing()]), { now: NOW + 20 });
  assert.equal(again.status, 429);
  assert.equal(again.headers.get("Retry-After"), "40");
  assert.equal((await again.json()).retry_after, 40);
  assert.equal((await post(env, report(2, [listing()]), { now: NOW + 20 })).status, 200, "another install is not held up");
  assert.equal((await post(env, report(1, [listing()]), { now: NOW + 60 })).status, 200);
});

test("a few installs a day from one address, then 429 until the day turns", async () => {
  const env = relay();
  const address = "198.51.100.4";
  for (let n = 1; n <= 4; n++) assert.equal((await post(env, report(n, [listing()]), { address })).status, 200, `install ${n}`);
  const fifth = await post(env, report(5, [listing()]), { address });
  assert.equal(fifth.status, 429);
  assert.equal((await fifth.json()).error, "installs");
  assert.equal((await post(env, report(1, [listing()]), { address, now: NOW + 61 })).status, 200, "the first four go on");
  const tomorrow = NOW + Number(fifth.headers.get("Retry-After"));
  assert.equal((await post(env, report(5, [listing()]), { address, now: tomorrow })).status, 200);
});

test("the same listing from many installs in one hour is one row; another hour is another", async () => {
  const env = relay();
  const at = Math.floor(NOW / HOUR) * HOUR + 1800;
  for (let n = 1; n <= 5; n++) await post(env, report(n, [listing({ seen: at - n })]), { now: at });
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 1);
  await post(env, report(9, [listing({ seen: at + HOUR })]), { now: at + HOUR });
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 2);
  // Another price, quantity or shop is another listing.
  await post(env, report(10, [listing({ seen: at, price: 12001 }), listing({ seen: at, qty: 50 }), listing({ seen: at, shop: shop(2) })]), { now: at });
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 5);
});

test("a repeat keeps its first reporter, and only turns sold or moves seen on", async () => {
  const env = relay();
  const at = Math.floor(NOW / HOUR) * HOUR + 60;
  await post(env, report(1, [listing({ seen: at, channel: 3 })]), { now: at });
  const [first] = env.DB.rows("SELECT * FROM listings");
  await post(env, report(2, [listing({ seen: at + 60, channel: 4 })]), { now: at + 60 });
  assert.deepEqual(env.DB.rows("SELECT * FROM listings")[0], first, "a minute later: no write");
  await post(env, report(3, [listing({ seen: at + 700, channel: 5, sold: true })]), { now: at + 700 });
  const [later] = env.DB.rows("SELECT * FROM listings");
  assert.equal(later.install, first.install);
  assert.equal(later.sold, 1);
  assert.equal(later.channel, 5);
  assert.equal(later.seen, at + 700);
  await post(env, report(4, [listing({ seen: at + 1400, sold: false })]), { now: at + 1400 });
  assert.equal(env.DB.rows("SELECT * FROM listings")[0].sold, 1, "sold stays sold");
});

test("two pieces of equipment at one price in one shop are two offers", async () => {
  const env = relay();
  const glove = stats => listing({ item: 1082002, qty: 1, stats });
  const response = await post(env, report(1, [glove({ WATK: 3 }), glove({ WATK: 4 }), glove({ WATK: 3 })]));
  assert.deepEqual(await response.json(), { accepted: 3, dropped: 0 });
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 2);
});

test("prices: the week's figures, an item needing three installs, one install unable to move it", async () => {
  const env = relay();
  const at = NOW;
  // Three honest installs see four shops' Steel Ore; the flooder lists 150 fake shops at 1 meso.
  await post(env, report(1, [listing({ shop: shop(1), price: 10000 }), listing({ shop: shop(2), price: 12000 })]), { now: at });
  await post(env, report(2, [listing({ shop: shop(3), price: 11000, sold: true })]), { now: at });
  await post(env, report(3, [listing({ shop: shop(4), price: 13000, channel: 9, room: 2 })]), { now: at });
  await post(env, report(4, Array.from({ length: 150 }, (_, i) => listing({ shop: shop(1000 + i), price: 1 }))), { now: at });
  // An item only two installs saw.
  await post(env, report(5, [listing({ item: 4011000, shop: shop(5) })]), { now: at });
  await post(env, report(6, [listing({ item: 4011000, shop: shop(6) })]), { now: at });

  const response = await get(env, "/v1/prices", { now: at });
  assert.equal(response.status, 200);
  assert.match(response.headers.get("Cache-Control"), /max-age=600/);
  const prices = await response.json();
  assert.equal(prices.updated, at);
  assert.deepEqual(Object.keys(prices.items), ["4004000"]);
  const ore = prices.items["4004000"];
  assert.ok(ore.median >= 10000 && ore.median <= 13000, `median ${ore.median}`);
  assert.equal(ore.listed, 153);
  assert.equal(ore.sold7d, 1);
  assert.deepEqual(ore.cheapest, { price: 10000, channel: 3, room: 7, seen: at - 60 }, "the 1-meso pranks are under half the median");
});

test("prices: the same offer over many hours counts once; a week-old one not at all", async () => {
  const env = relay();
  let t = NOW;
  for (let h = 0; h < 5; h++, t += HOUR) {
    for (let n = 1; n <= 3; n++) await post(env, report(n + 10 * h, [listing({ shop: shop(n), price: 1000 * n, seen: t })]), { now: t });
  }
  const ore = (await (await get(env, "/v1/prices", { now: t })).json()).items["4004000"];
  assert.equal(ore.listed, 3);
  assert.equal(ore.median, 2000);
  await cron(env, t + 8 * 24 * HOUR);
  assert.deepEqual((await (await get(env, "/v1/prices", { now: t + 8 * 24 * HOUR })).json()).items, {});
});

test("the cron keeps a snapshot, and prices are served from it until it is stale", async () => {
  const env = relay();
  for (let n = 1; n <= 3; n++) await post(env, report(n, [listing({ shop: shop(n) })]));
  await cron(env, NOW);
  await post(env, report(4, [listing({ item: 4011000 })]), { now: NOW + 60 });
  const before = env.DB.queries;
  const served = await (await get(env, "/v1/prices", { now: NOW + 300 })).json();
  assert.equal(served.updated, NOW);
  assert.equal(env.DB.queries - before, 1, "one read of the snapshot");
  const stale = await (await get(env, "/v1/prices", { now: NOW + 21 * 60 })).json();
  assert.equal(stale.updated, NOW + 21 * 60);
});

test("retention: rows older than 30 days and yesterday's rate-limit rows and salt are deleted", async () => {
  const env = relay();
  await post(env, report(1, [listing()]), { now: NOW });
  const later = NOW + 23 * HOUR;
  await post(env, report(2, [listing({ seen: later - 60 })]), { now: later });
  await cron(env, NOW + 29 * 24 * HOUR);
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 2);
  assert.equal(env.DB.rows("SELECT * FROM salts").length, 0);
  assert.equal(env.DB.rows("SELECT * FROM clients").length, 0);
  assert.equal(env.DB.rows("SELECT * FROM installs").length, 0);
  await cron(env, NOW + 30 * 24 * HOUR + 2 * HOUR);
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 1);
  await cron(env, later + 31 * 24 * HOUR);
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 0);
});

test("equip: the newest points with stats, once three installs listed the item", async () => {
  const env = relay();
  const glove = (n, watk, price) => listing({ item: 1082002, qty: 1, shop: shop(n), price, stats: { WATK: watk, DEX: 1 }, seen: NOW - 100 + n });
  await post(env, report(1, [glove(1, 3, 50000)]));
  await post(env, report(2, [glove(2, 4, 90000)]));
  assert.deepEqual(await (await get(env, "/v1/equip/1082002")).json(), { points: [] });
  await post(env, report(3, [glove(3, 5, 200000)]));
  const { points } = await (await get(env, "/v1/equip/1082002")).json();
  assert.deepEqual(points[0], { stats: { DEX: 1, WATK: 5 }, price: 200000, seen: NOW - 97 });
  assert.equal(points.length, 3);
  assert.equal((await get(env, "/v1/equip/4004000")).status, 404);
  assert.equal((await get(env, "/v1/equip/abc")).status, 404);
});

test("equip keeps the last 500 points", async () => {
  const env = relay();
  for (let n = 0; n < 4; n++) {
    const many = Array.from({ length: 200 }, (_, i) => listing({ item: 1082002, qty: 1, shop: shop(n * 1000 + i), price: 1000 + i, stats: { WATK: n } }));
    await post(env, report(n + 1, many));
  }
  assert.equal((await (await get(env, "/v1/equip/1082002")).json()).points.length, 500);
});

test("CORS: the site only; another site's page is refused, the app sends no Origin", async () => {
  const env = relay();
  const ok = await post(env, report(1, [listing()]), { origin: SITE });
  assert.equal(ok.headers.get("Access-Control-Allow-Origin"), SITE);
  const foreign = await post(env, report(2, [listing()]), { origin: "https://example.com" });
  assert.equal(foreign.status, 403);
  assert.equal(foreign.headers.get("Access-Control-Allow-Origin"), null);
  assert.equal((await get(env, "/v1/prices", { origin: "https://example.com" })).status, 403);
  assert.equal((await get(env, "/v1/prices", { origin: "http://localhost:8000" })).status, 403);
  const read = await get(env, "/v1/prices", { origin: SITE });
  assert.equal(read.headers.get("Access-Control-Allow-Origin"), SITE);
  const preflight = await handle(new Request("https://listings.maple.observer/v1/listings", { method: "OPTIONS", headers: { Origin: SITE } }), env, undefined, NOW);
  assert.equal(preflight.status, 204);
  assert.equal(env.DB.rows("SELECT * FROM listings").length, 1);
});

test("unknown routes and methods are 404", async () => {
  const env = relay();
  assert.equal((await get(env, "/v1/listings")).status, 404);
  assert.equal((await get(env, "/")).status, 404);
  const put = await handle(new Request("https://listings.maple.observer/v1/prices", { method: "POST", body: "{}" }), env, undefined, NOW);
  assert.equal(put.status, 404);
});

test("the address limiter is asked before the body is read", async () => {
  const env = { ...relay(), POST_LIMIT: { limit: async () => ({ success: false }) } };
  const response = await post(env, null, { raw: "x".repeat(100) });
  assert.equal(response.status, 429);
  assert.equal(response.headers.get("Retry-After"), "10");
  assert.equal(env.DB.queries, 0);
});
