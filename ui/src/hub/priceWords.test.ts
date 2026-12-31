import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

// Owner, Dec 31 2026: the app names no rate, no monthly figure and no price of a use. A publik plan covers it.
const root = new URL("../../../", import.meta.url);
const files = [
  "README.md",
  "src-tauri/src/publik.rs",
  ...readdirSync(new URL("ui/src/hub/", root))
    .filter((n) => /\.tsx?$/.test(n) && !n.includes(".test."))
    .map((n) => `ui/src/hub/${n}`),
];

test("no rate, monthly figure or price of a use in the publik texts", () => {
  for (const file of files) {
    const shipped = readFileSync(new URL(file, root), "utf8").split("#[cfg(test)]")[0];
    const bad = /50 ?% of|list price|half the|at cost|under \$\d|\$[\d.]+ for each minute/i.exec(shipped);
    assert.equal(bad, null, `${file}: ${bad?.[0]}`);
  }
});
