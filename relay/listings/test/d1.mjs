// D1, the part of its API the relay uses, over Node's own SQLite (node:sqlite), with the real migrations applied: the
// tests run the relay's SQL as written.
import { readFileSync, readdirSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";

const MIGRATIONS = new URL("../migrations/", import.meta.url);

export function database() {
  const sqlite = new DatabaseSync(":memory:");
  for (const file of readdirSync(MIGRATIONS).filter(f => f.endsWith(".sql")).sort()) {
    sqlite.exec(readFileSync(new URL(file, MIGRATIONS), "utf8"));
  }
  return new D1(sqlite);
}

class D1 {
  constructor(sqlite) {
    this.sqlite = sqlite;
    this.queries = 0;
  }
  prepare(sql) {
    return new Statement(this, sql, []);
  }
  /** D1 runs a batch as one transaction. */
  async batch(statements) {
    this.sqlite.exec("BEGIN");
    try {
      const results = [];
      for (const s of statements) results.push(await s.all());
      this.sqlite.exec("COMMIT");
      return results;
    } catch (error) {
      this.sqlite.exec("ROLLBACK");
      throw error;
    }
  }
  /** Rows of a table, for the tests' own checks. */
  rows(sql, ...params) {
    return this.sqlite.prepare(sql).all(...params).map(r => ({ ...r }));
  }
}

class Statement {
  constructor(db, sql, params) {
    this.db = db;
    this.sql = sql;
    this.params = params;
  }
  bind(...params) {
    for (const p of params) {
      if (p !== null && typeof p !== "number" && typeof p !== "string") throw new TypeError(`D1 cannot bind ${typeof p}`);
    }
    return new Statement(this.db, this.sql, params);
  }
  async all() {
    this.db.queries++;
    const results = this.db.sqlite.prepare(this.sql).all(...this.params).map(r => ({ ...r }));
    return { success: true, results };
  }
  async run() {
    return this.all();
  }
  async first(column) {
    const { results } = await this.all();
    if (!results.length) return null;
    return column === undefined ? results[0] : results[0][column];
  }
}
