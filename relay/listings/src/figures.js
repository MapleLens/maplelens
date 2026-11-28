// The shared price figures, from the week's offers. Pure: storage hands in rows, this hands back the JSON.
//
// An offer is one listing (shop + item + price + qty + stats) however many hours and installs saw it; it belongs to
// the install that reported it first. Each item's figures need offers from `MIN_INSTALLS` installs, and no install
// weighs more than `INSTALL_CAP` offers or more than the next-heaviest install: so no single install holds half of an
// item's weight, and one install alone cannot place the median where it likes (it can hold a third: enough to tug a
// quartile, which is why the cheapest offer's floor is set from the median).

export const MIN_INSTALLS = 3;
/** An honest player browsing the market sees many shops' offers of one item; past this many their offers share it. */
export const INSTALL_CAP = 5;
/** A shop seen hours ago may have closed: the cheapest offer is only as old as this. */
export const CHEAPEST_WINDOW_S = 6 * 3600;
/** An offer under this share of the median is more often a typo or a prank than a bargain anyone could reach. The
 *  median, not a quartile: one install can hold a third of the weight, enough to set the lower quartile. */
export const CHEAPEST_FLOOR = 0.5;

/**
 * `offers`: `{item, install, price, sold, seen}` per offer of the week. `recent`: `{item, price, channel, room, seen,
 * key}` per unsold offer of the last `CHEAPEST_WINDOW_S`, `key` naming its offer in `soldKeys` (offers seen sold since).
 * Returns the `items` object of `GET /v1/prices`.
 */
export function figures(offers, recent = [], soldKeys = new Set()) {
  const byItem = groupBy(offers, o => o.item);
  const cheap = groupBy(recent.filter(r => !soldKeys.has(r.key)), r => r.item);
  const items = {};
  for (const [item, list] of byItem) {
    const weighted = weigh(list);
    if (!weighted) continue;
    const median = percentile(weighted, 0.5);
    items[item] = {
      median,
      p25: percentile(weighted, 0.25),
      p75: percentile(weighted, 0.75),
      listed: list.filter(o => !o.sold).length,
      sold7d: list.filter(o => o.sold).length,
      cheapest: cheapest(cheap.get(item) || [], median),
    };
  }
  return items;
}

/** `[{price, weight}]` sorted by price, or null when too few installs reported the item. */
export function weigh(list) {
  const byInstall = groupBy(list, o => o.install);
  if (byInstall.size < MIN_INSTALLS) return null;
  const totals = [...byInstall].map(([install, own]) => ({ install, own, weight: Math.min(own.length, INSTALL_CAP) }));
  totals.sort((a, b) => b.weight - a.weight);
  // The heaviest install weighs no more than the next: with 3+ installs it then holds less than half the weight.
  totals[0].weight = Math.min(totals[0].weight, totals[1].weight);
  const points = totals.flatMap(t => t.own.map(o => ({ price: o.price, weight: t.weight / t.own.length })));
  return points.sort((a, b) => a.price - b.price);
}

/** The lowest price at which `share` of the weight is reached (a weighted lower percentile: always a real price). */
export function percentile(points, share) {
  const total = points.reduce((sum, p) => sum + p.weight, 0);
  let seen = 0;
  for (const p of points) {
    seen += p.weight;
    // A little slack for the sum of fractions: 1/3 + 1/3 + 1/3 must reach 1.
    if (seen >= share * total - 1e-9) return p.price;
  }
  return points[points.length - 1].price;
}

function cheapest(recent, median) {
  let best = null;
  for (const r of recent) {
    if (r.price < median * CHEAPEST_FLOOR) continue;
    if (!best || r.price < best.price || (r.price === best.price && r.seen > best.seen)) best = r;
  }
  return best && { price: best.price, channel: best.channel, room: best.room, seen: best.seen };
}

function groupBy(list, key) {
  const groups = new Map();
  for (const entry of list) {
    const k = key(entry);
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(entry);
  }
  return groups;
}
