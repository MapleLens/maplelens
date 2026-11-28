// npm test — the figures: weighted percentiles, the three-install gate, each install's weight capped.
import assert from "node:assert/strict";
import test from "node:test";

import { INSTALL_CAP, figures, percentile, weigh } from "../src/figures.js";

const offer = (install, price, fields = {}) => ({ item: 4004000, install, price, sold: false, seen: 1000, ...fields });

test("percentiles of equal weights are the plain ones", () => {
  const points = [10, 20, 30, 40, 50].map(price => ({ price, weight: 1 }));
  assert.equal(percentile(points, 0.5), 30);
  assert.equal(percentile(points, 0.25), 20);
  assert.equal(percentile(points, 0.75), 40);
  assert.equal(percentile([{ price: 7, weight: 1 / 3 }, { price: 8, weight: 1 / 3 }, { price: 9, weight: 1 / 3 }], 1), 9);
});

test("an item seen by fewer than three installs has no figures", () => {
  assert.deepEqual(figures([offer("a", 10), offer("a", 11), offer("b", 12), offer("b", 13)]), {});
  assert.ok(figures([offer("a", 10), offer("b", 12), offer("c", 13)])[4004000]);
});

test("one install flooding an item cannot move its median", () => {
  const honest = [offer("b", 100), offer("c", 102), offer("d", 98), offer("e", 101)];
  const flood = Array.from({ length: 500 }, (_, i) => offer("a", 1 + i));
  const items = figures([...honest, ...flood]);
  assert.equal(figures(honest)[4004000].median, 100);
  assert.ok(items[4004000].median >= 98 && items[4004000].median <= 102, `median ${items[4004000].median}`);
  // Flooding high instead: the same.
  const high = figures([...honest, ...Array.from({ length: 500 }, () => offer("a", 10_000_000))]);
  assert.ok(high[4004000].median >= 98 && high[4004000].median <= 102);
});

test("with exactly three installs no one of them decides the median", () => {
  // The flooder is capped at the next install's weight: a third of the total.
  const items = figures([...Array.from({ length: 50 }, () => offer("a", 1)), offer("b", 100), offer("c", 110)]);
  assert.equal(items[4004000].median, 100);
});

test("an install's weight is capped, then shared among its offers", () => {
  const list = [...Array.from({ length: 20 }, (_, i) => offer("a", i + 1)), ...Array.from({ length: 10 }, () => offer("b", 50)), offer("c", 60)];
  const points = weigh(list);
  const total = points.reduce((s, p) => s + p.weight, 0);
  // b: min(10, cap) = 5; a: min(20, cap) = 5, then no more than b; c: 1.
  assert.equal(total, INSTALL_CAP + INSTALL_CAP + 1);
  assert.ok(points.filter(p => p.price <= 20).every(p => Math.abs(p.weight - INSTALL_CAP / 20) < 1e-12));
});

test("listed and sold are counted apart, both in the percentiles", () => {
  const items = figures([offer("a", 100), offer("b", 200, { sold: true }), offer("c", 300), offer("c", 400, { sold: true })]);
  assert.deepEqual({ ...items[4004000], cheapest: undefined }, { median: 200, p25: 100, p75: 300, listed: 2, sold7d: 2, cheapest: undefined });
});

test("the cheapest offer: unsold, recent, not absurdly under the market, newest on a tie", () => {
  const week = [offer("a", 100), offer("b", 110), offer("c", 120), offer("d", 130)];
  const recent = [
    { item: 4004000, price: 10, channel: 1, room: 1, seen: 900, key: "prank" },
    { item: 4004000, price: 95, channel: 2, room: 3, seen: 900, key: "old" },
    { item: 4004000, price: 95, channel: 5, room: 6, seen: 950, key: "new" },
    { item: 4004000, price: 60, channel: 7, room: 8, seen: 990, key: "gone" },
  ];
  const items = figures(week, recent, new Set(["gone"]));
  assert.deepEqual(items[4004000].cheapest, { price: 95, channel: 5, room: 6, seen: 950 });
  assert.equal(figures(week, [])[4004000].cheapest, null);
});
