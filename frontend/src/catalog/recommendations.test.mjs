import assert from "node:assert/strict";
import test from "node:test";
import {
  getRecommendedCatalogApps,
  recommendationLookupIds,
} from "./recommendations.ts";

test("defer lookup during preparation and retry, including a hidden Discover", () => {
  const ids = "firefox\nvlc";
  assert.equal(recommendationLookupIds(ids, true, true), null);
  assert.equal(recommendationLookupIds(ids, false, false), null);
  // A settled attempt, even a failure, permits the normal fallback path.
  assert.deepEqual(recommendationLookupIds(ids, true, false), [
    "firefox",
    "vlc",
  ]);
  assert.equal(recommendationLookupIds(ids, true, true), null);
  assert.deepEqual(recommendationLookupIds("", true, false), []);
});

test("resolve all recommendation batches in order after preparation", async (t) => {
  const batches = [];
  const ids = Array.from({ length: 148 }, (_, i) => String(i));
  const previous = globalThis.window;
  t.after(() => {
    globalThis.window = previous;
  });
  globalThis.window = {
    __TAURI_INTERNALS__: {
      invoke: async (_, { ids }) => {
        batches.push(ids.length);
        return ids.map((id) => ({ id }));
      },
    },
  };
  const apps = await getRecommendedCatalogApps(
    recommendationLookupIds(ids.join("\n"), true, false),
  );
  assert.deepEqual(batches, [40, 40, 40, 28]);
  assert.deepEqual(
    apps.map((app) => app.id),
    ids,
  );
});
