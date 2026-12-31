import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// Owner, Dec 31 2026: a person's use is never shown as money: not for the week or month, not for the last request.
const read = (f: string) => readFileSync(new URL(`../../../${f}`, import.meta.url), "utf8").split("#[cfg(test)]")[0];

test("the settings card and its status carry no amount of a use", () => {
  for (const file of ["ui/src/hub/SettingsPane.tsx", "ui/src/hub/api.ts", "src-tauri/src/publik.rs"]) {
    const bad = /last_charge|used this week|This week \{\}/.exec(read(file));
    assert.equal(bad, null, `${file}: ${bad?.[0]}`);
  }
});
