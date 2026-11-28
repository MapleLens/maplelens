// npm test — what a report may say: every field's range, and what is dropped.
import assert from "node:assert/strict";
import test from "node:test";

import { MAX_LISTINGS, envelope, equipId, listing } from "../src/validate.js";

const NOW = 1_800_000_000;
const good = (fields = {}) => ({
  item: 4004000,
  price: 12000,
  qty: 100,
  sold: false,
  channel: 3,
  room: 7,
  shop: "0123456789abcdef",
  seen: NOW - 60,
  stats: null,
  ...fields,
});

test("a well-formed listing is kept as stored", () => {
  assert.deepEqual(listing(good(), NOW), { ...good(), sold: 0, stats: "" });
  assert.equal(listing(good({ sold: true }), NOW).sold, 1);
  assert.equal(listing(good({ channel: null, room: null }), NOW).channel, null);
});

test("ids, prices and quantities out of range are dropped", () => {
  for (const item of [0, 999_999, 6_000_000, 4004000.5, "4004000", -1, null]) assert.equal(listing(good({ item }), NOW), null, `item ${item}`);
  for (const price of [0, -5, 2_147_483_648, 1.5, "100", Number.NaN, Infinity]) assert.equal(listing(good({ price }), NOW), null, `price ${price}`);
  for (const qty of [0, 32_768, 2.5, null]) assert.equal(listing(good({ qty }), NOW), null, `qty ${qty}`);
  for (const channel of [0, 41, "3", 1.5]) assert.equal(listing(good({ channel }), NOW), null, `channel ${channel}`);
  for (const room of [0, 100, "7"]) assert.equal(listing(good({ room }), NOW), null, `room ${room}`);
  for (const sold of [0, 1, "true", null]) assert.equal(listing(good({ sold }), NOW), null, `sold ${sold}`);
  assert.ok(listing(good({ price: 2_147_483_647, qty: 32_767, channel: 40, room: 99 }), NOW));
});

test("a shop is 16 lowercase hex characters, nothing else (no names)", () => {
  for (const shop of ["0123456789ABCDEF", "0123456789abcde", "0123456789abcdef0", "ShopOwner's shop", "", 12]) {
    assert.equal(listing(good({ shop }), NOW), null, `shop ${shop}`);
  }
});

test("seen: within the last day, a little clock skew taken as now, the future refused", () => {
  assert.ok(listing(good({ seen: NOW - 24 * 3600 }), NOW));
  assert.equal(listing(good({ seen: NOW - 24 * 3600 - 1 }), NOW), null);
  assert.equal(listing(good({ seen: NOW + 120 }), NOW).seen, NOW);
  assert.equal(listing(good({ seen: NOW + 301 }), NOW), null);
  assert.equal(listing(good({ seen: String(NOW) }), NOW), null);
});

test("stats: equipment only, known keys, integers, stored in one order", () => {
  const glove = good({ item: 1082002, qty: 1, stats: { WATK: 3, DEX: 2 } });
  assert.equal(listing(glove, NOW).stats, '{"DEX":2,"WATK":3}');
  assert.equal(listing({ ...glove, stats: { DEX: 2, WATK: 3 } }, NOW).stats, '{"DEX":2,"WATK":3}');
  assert.equal(listing({ ...glove, stats: { WATK: 3, CRIT: 9 } }, NOW), null, "unknown key");
  assert.equal(listing({ ...glove, stats: { WATK: 3.5 } }, NOW), null);
  assert.equal(listing({ ...glove, stats: { WATK: 10_000 } }, NOW), null);
  assert.equal(listing({ ...glove, stats: { WATK: "3" } }, NOW), null);
  assert.equal(listing({ ...glove, stats: {} }, NOW), null, "empty: send null");
  assert.equal(listing({ ...glove, stats: [3] }, NOW), null);
  assert.equal(listing(good({ stats: { STR: 1 } }), NOW), null, "an ore has no stats");
  assert.ok(listing({ ...glove, stats: { SPEED: -999 } }, NOW));
});

test("a listing with a missing or an extra field is dropped", () => {
  const { room, ...missing } = good();
  assert.equal(listing(missing, NOW), null);
  assert.equal(listing(good({ name: "ShopOwner" }), NOW), null);
  assert.equal(listing(null, NOW), null);
  assert.equal(listing([good()], NOW), null);
  assert.equal(listing("listing", NOW), null);
});

test("the envelope: version, install id, at most 200 listings, nothing else", () => {
  const install = "0123456789abcdef0123456789abcdef";
  assert.deepEqual(envelope({ v: 1, install, listings: [] }), { install, listings: [] });
  assert.equal(envelope({ v: 2, install, listings: [] }).error, "version");
  assert.equal(envelope({ v: 1, install: install.toUpperCase(), listings: [] }).error, "install");
  assert.equal(envelope({ v: 1, install: install.slice(1), listings: [] }).error, "install");
  assert.equal(envelope({ v: 1, install, listings: {} }).error, "listings");
  assert.equal(envelope({ v: 1, install, listings: Array(MAX_LISTINGS + 1).fill(good()) }).error, "too many listings");
  assert.ok(envelope({ v: 1, install, listings: Array(MAX_LISTINGS).fill(good()) }).listings);
  assert.equal(envelope({ v: 1, install, listings: [], player: "ShopOwner" }).error, "body");
  assert.equal(envelope(null).error, "body");
  assert.equal(envelope([]).error, "body");
});

test("equipment ids for /v1/equip/<id>", () => {
  assert.equal(equipId("1082002"), 1082002);
  for (const text of ["4004000", "01082002", "1082002 ", "108200", "1e6", "-1082002", ""]) assert.equal(equipId(text), null, text);
});
