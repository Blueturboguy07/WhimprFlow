import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// Node cannot load .tsx, so these checks read the source of the bar.
const bar = readFileSync(new URL("./FlowBar.tsx", import.meta.url), "utf8");

test("while the words are processed the bar shows a turning circle, not a word", () => {
  assert.doesNotMatch(bar, /"Working(…|\.\.\.)"/);
  assert.match(bar, /processing \? \(\s*<>\s*<style>\{spinnerCss\}<\/style>\s*<span className="whimpr-spinner"/);
  assert.match(bar, /role="img" aria-label="WhimprFlow is processing your words"/);
});

test("with reduce motion the circle does not turn and its brightness changes", () => {
  const reduced = bar.match(/@media \(prefers-reduced-motion: reduce\) \{([\s\S]*?)\n\}/)?.[1] ?? "";
  assert.match(reduced, /animation: whimpr-glow/);
  assert.doesNotMatch(reduced, /whimpr-turn/);
  assert.match(bar, /@keyframes whimpr-glow \{[^\n]*opacity/);
});
