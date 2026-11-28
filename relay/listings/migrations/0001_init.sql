-- The listings relay's database (D1). Apply: npx wrangler d1 migrations apply maplelens-listings --remote
-- Nothing here names a player or holds an IP address: see README.md, "Privacy".

-- One row per listing per hour of sighting: the same listing reported by many installs, or many times in an hour, is
-- one row. `stats` is "" except on equipment, where it is part of the key (two gloves at one price are two offers).
-- `install` is the SHA-256 (first 16 bytes, hex) of the first reporter's random install id. Kept 30 days.
CREATE TABLE listings (
  shop TEXT NOT NULL,
  item INTEGER NOT NULL,
  price INTEGER NOT NULL,
  qty INTEGER NOT NULL,
  stats TEXT NOT NULL DEFAULT '',
  hour INTEGER NOT NULL,
  sold INTEGER NOT NULL,
  channel INTEGER,
  room INTEGER,
  seen INTEGER NOT NULL,
  install TEXT NOT NULL,
  PRIMARY KEY (shop, item, price, qty, stats, hour)
) WITHOUT ROWID;
CREATE INDEX listings_hour ON listings (hour);
CREATE INDEX listings_item ON listings (item, seen);

-- When each install last posted (hashed like `listings.install`): one POST a minute. Kept a day.
CREATE TABLE installs (
  id TEXT PRIMARY KEY,
  last INTEGER NOT NULL
) WITHOUT ROWID;

-- Which installs posted from an address today, the address hashed with that day's salt: a few installs per address.
CREATE TABLE clients (
  day INTEGER NOT NULL,
  ip TEXT NOT NULL,
  install TEXT NOT NULL,
  PRIMARY KEY (day, ip, install)
) WITHOUT ROWID;

-- The day's random salt. Deleted the next day, after which no hashed address can be tested against a guess.
CREATE TABLE salts (
  day INTEGER PRIMARY KEY,
  salt TEXT NOT NULL
);

-- The latest `GET /v1/prices` answer, computed every 10 minutes by the cron trigger.
CREATE TABLE snapshot (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  at INTEGER NOT NULL,
  body TEXT NOT NULL
);
