import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "../report/publik-report.js";

test("the step \"Found a bug? Have an idea?\" has the words of publik, and the Hub shows it after the set up", () => {
  PublikReport.mount({ app: "WhimprFlow", target: null });
  assert.deepEqual(PublikReport.stepWords(), {
    title: "Found a bug? Have an idea?",
    text: "Press this button at the top right at any time. Tell us what is broken, what you miss, or what you think of WhimprFlow.",
    reply: "Leave your email, and we will respond to you within 24 hours.",
    send: "Send Feedback",
    ok: "Got It",
  });
  // Node cannot load .tsx, so this reads the source of the Hub.
  const app = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(app, /quiet\.current = known && !settingUp && asrModel\.state !== "loading"/);
  assert.match(app, /PublikReport\.step\(\{ ready: \(\) => quiet\.current \}\)/);
});
