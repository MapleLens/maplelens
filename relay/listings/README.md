# MapleLens listings relay

A Cloudflare Worker at `https://listings.maple.observer` that collects the shop listings MapleLens players see on their
own screens (other players' stores, and their own Sold Items list) and serves shared price figures made from them. No
accounts and no player names: an install is a random id the app makes once, a shop is a hash the client makes, and an
address is used only to rate-limit.

This is MapleLens's own data, next to MesoWatch's, never instead of it: MesoWatch's list stays the primary price
source (through `prices.maple.observer`, AGENTS.md rule 2) and nothing of it is ever sent here or stored here. This
relay holds only what MapleLens players read off their own screens.

| Route | Answers |
| --- | --- |
| `POST /v1/listings` | `{"accepted":n,"dropped":n}` for `{"v":1,"install":"<32 hex>","listings":[...]}` |
| `GET /v1/prices` | `{"updated":unix,"items":{"<id>":{"median","p25","p75","listed","sold7d","cheapest"}}}`, cached 10 minutes |
| `GET /v1/equip/<id>` | `{"points":[{"stats":{...},"price":n,"seen":unix}]}`: the newest 500 offers of one equipment with stats |

A listing is `{"item","price","qty","sold","channel","room","shop","seen","stats"}`, every key present:

| Field | Accepted |
| --- | --- |
| `item` | integer 1000000-5999999 (the game's item id) |
| `price` | integer mesos **for one item** (a bundle's price over its size), 1-2147483647 (the meso cap) |
| `qty` | integer items offered or sold, 1-32767 |
| `sold` | boolean |
| `channel`, `room` | null, or integers 1-40 and 1-99 |
| `shop` | 16 lowercase hex characters (the client's hash; never a name) |
| `seen` | unix seconds within the last 24 h; up to 5 minutes ahead is taken as now (clock skew), further is refused |
| `stats` | null, or 1-16 keys of `STR DEX INT LUK HP MP WATK MATK WDEF MDEF ACC AVOID SPEED JUMP SLOTS HANDS`, integers -999-9999; equipment (1xxxxxx) only |

A listing with any field wrong, missing or extra is dropped and counted in `dropped`; the others still count. The whole
request is refused for a bad envelope (400: `v` other than 1, an install id not 32 lowercase hex characters, an extra
top-level key, more than 200 listings) or a body over 64 KB (413). `src/validate.js` is the whole list.

The figures (`src/figures.js`), over the last 7 days, per item:
- An **offer** is one listing (shop + item + price + qty, + stats for equipment) however many hours and installs saw
  it; it belongs to the install that reported it first. `listed` counts the unsold offers, `sold7d` the sold ones.
- `median`, `p25`, `p75` are weighted percentiles of the offers' prices (sold and unsold alike), always a real price.
- An item appears only once offers from **3 installs** are in. Each install's weight is its offer count capped at 5,
  and the heaviest install never weighs more than the next one, so no install holds half an item's weight: one install
  alone cannot set the median, however many offers it posts (tested: 500 fake offers against four honest ones).
- `cheapest` is the lowest unsold offer seen in the last 6 hours at no less than half the median (an offer far under
  the market is a typo or a prank more often than a bargain), newest first on a tie; null when there is none. Half the
  median, not a quartile: one install can hold a third of the weight, enough to set the lower quartile.
- `/v1/equip/<id>` lists points once 3 installs have listed that equipment with stats (30 days), else none.

A cron trigger computes the figures every 10 minutes into one snapshot row, which `GET /v1/prices` serves (computed on
request only if the cron has missed 20 minutes); both GET routes are cached at the edge for 10 minutes. The cron also
deletes what is past its retention (below).

## Why D1

D1 (SQLite) because the work is relational: the dedupe is a primary key (`INSERT ... ON CONFLICT`, a repeat costs no
write), the figures are a `GROUP BY` over a week of rows run inside the database rather than in the Worker's CPU time,
retention is one `DELETE` on an indexed hour, and the per-install minute is one atomic upsert with `RETURNING`.
- KV is eventually consistent (a minute per location: the push relay learned that) and cannot query or aggregate:
  every report would rewrite whole per-item blobs, racing other reporters.
- A Durable Object (SQLite) per item would serialize writes nicely, but the price list needs every item at once: one
  object per item is thousands of requests per snapshot, and one object for everything is D1 with fewer tools
  (migrations, `wrangler d1 execute`, Time Travel backups).
- Analytics Engine samples and cannot dedupe.

`test/d1.mjs` runs the same SQL on Node's own SQLite (`node:sqlite`, Node 22.13+) with `migrations/` applied, so the
tests exercise the real queries.

## Limits and abuse model

| Limit | Key | Allows | Where |
| --- | --- | --- | --- |
| `POST_LIMIT` | address | 10 POSTs a minute | Workers rate limiting, before the body is read |
| `READ_LIMIT` | address | 60 GETs a minute | Workers rate limiting |
| Install minute | install (hashed) | 1 POST a minute; 429 with `Retry-After` | D1 (`installs`) |
| Installs per address | address (hashed, daily salt) | 4 installs a UTC day; the fifth 429 until the day turns | D1 (`clients`) |
| Body | | 64 KB, 200 listings | the Worker |
| Firewall | address | 30 requests per 10 s, blocked 10 s | the `maple.observer` zone's one rule (shared with `push.` and `prices.`) |

Workers rate limiting counts per data centre and settles after the fact (a brake: see `relay/push/README.md`); the
two D1 limits are exact, and the zone's firewall rule is the hard ceiling before the Worker runs.

What it is built against:
- **One install inflating or crushing a price.** Capped weight and the next-heaviest rule above: it cannot move a
  median alone. The 3-install gate keeps an item off the list until several players saw it.
- **Many made-up installs.** Install ids cost nothing, so they are bounded where they come from: 4 a day per address,
  each posting once a minute. A farm of addresses (a botnet, many proxies) can still outvote real players on an item
  few of them watch: that is the accepted limit of an anonymous database, the same as any review site without
  accounts. The figures are labelled shared, next to MesoWatch's, never instead of them.
- **Replaying one real listing.** It is one offer per hour however often or by whomever it is sent, and one offer in
  the figures across hours.
- **Pranks at 1 meso.** They count with their install's capped weight, and cannot be the `cheapest` (half the median).
- **Junk.** Strict validation, fixed stat keys, sizes cut off at 64 KB while reading (a body without Content-Length is
  read in chunks and dropped at the limit), and the address limiter asked before the body is read.
- **Other sites using it from their visitors' browsers.** CORS answers `https://maplelens.github.io` only, and any
  request carrying another `Origin` is refused (403): a `text/plain` POST needs no preflight, so the header alone would
  not stop a write. The Windows app sends no `Origin`.
- **Costs.** Free plan: 100,000 Worker requests and 100,000 D1 rows written a day, 5 million rows read. A report of
  200 listings writes at most 200 rows (repeats within 10 minutes write none), plus two rate-limit rows. The snapshot
  reads the week's rows every 10 minutes. Watch the dashboard's Workers and D1 metrics; the paid plan ($5 a month) lifts
  every limit far above this, and its CPU time (30 s against the free plan's 10 ms) matters once the snapshot's offers
  number in the hundred thousands.

## Privacy and retention

What is stored (`migrations/0001_init.sql`):
- `listings`: item, price, quantity, sold, channel, room, the client's shop hash, when it was seen, stats, and the
  first reporter's install id **hashed** (SHA-256, first 16 bytes): the database cannot be matched to an install's own
  files. Kept **30 days**, then deleted by the cron.
- `installs`: each hashed install's last POST time, for the minute limit. Deleted after a day.
- `clients`: which hashed installs posted from an address today, the address being an HMAC under **that day's random
  salt** (`salts`). Both are deleted once the day is over; after that no stored hash can be tested against a guessed
  address. The address itself is never stored.
- `snapshot`: the latest `GET /v1/prices` answer.

No player name, character name, chat, or IP address is accepted or stored; a `shop` must be 16 hex characters, so a
client cannot put a name there by mistake. The relay writes no request logs (`console` is never called). Cloudflare
sees each request's address to apply its rate limits.

## Deploy

Not deployed yet. Needs Node 22.13+ and the Cloudflare account that holds `maple.observer` (`npx wrangler login`).
From this folder:

1. Run the tests:
   ```bash
   npm test
   ```
2. Create the database, and put the `database_id` it prints into `wrangler.toml` (`[[d1_databases]]`):
   ```bash
   npx wrangler d1 create maplelens-listings
   ```
3. Create the tables:
   ```bash
   npx wrangler d1 migrations apply maplelens-listings --remote
   ```
4. Deploy. The first deploy creates the custom domain in `routes` (`listings.maple.observer`) and the cron trigger:
   ```bash
   npx wrangler deploy
   ```
5. Check: `GET https://listings.maple.observer/v1/prices` answers `{"updated":...,"items":{}}`.
6. The zone's firewall rule (`relay/push/README.md`, "Rate limits") matches `/*` on every host of `maple.observer`,
   so it covers this Worker with nothing to add. `workers_dev = false` keeps it off a `workers.dev` address no rule
   covers.

Later schema changes are new files in `migrations/` (`npx wrangler d1 migrations create maplelens-listings <name>`),
applied with step 3 before the deploy that needs them. Always deploy with this folder's config (`-c wrangler.toml` if
another `wrangler.*` file could be found above it).

Clients: the Windows app's (`crates/core`, being built) posts once a minute at most; the web page would need
`https://listings.maple.observer` in `connect-src` of `docs/app/index.html`'s Content Security Policy before it calls
it (AGENTS.md, "The site's origin holds secrets").
