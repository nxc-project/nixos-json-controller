import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { collections, specialInput, searchInput } from "./discover-special.ts";
import { shouldReuseSearchOnReturn } from "./discover-search-state.ts";

test("only exact reserved inputs open a special view, including after navigation", () => {
  for (const input of [":dev", ":starter", ":nya"]) {
    assert.equal(specialInput(searchInput(input)), input);
    assert.ok(
      shouldReuseSearchOnReturn("/apps/git", "/discover", input, input),
    );
  }
  for (const input of [
    "",
    ":Dev",
    ":nyan",
    ":dev ",
    " :nya",
    ":starter -a",
    ":unknown",
    "git -a",
    "$(echo :dev)",
  ]) {
    assert.equal(specialInput(input), null);
    assert.equal(specialInput(searchInput(input)), null);
  }
  assert.equal(searchInput(" git -a "), "git -a");
});
test("collections use distinct bundled attribute paths and purpose descriptions", () => {
  const { recommendations } = JSON.parse(
    readFileSync(
      new URL("../../public/data/recommendations.json", import.meta.url),
    ),
  );
  const ids = new Set();
  for (const { items } of Object.values(collections)) {
    for (const [id, purpose, description] of items) {
      assert.ok(
        recommendations.some((app) => app.id === id),
        id,
      );
      assert.ok(purpose && description);
      assert.ok(!ids.has(id));
      ids.add(id);
    }
  }
});
