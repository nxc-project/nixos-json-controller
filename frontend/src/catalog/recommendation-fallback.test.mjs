import assert from "node:assert/strict";
import test from "node:test";
import {
  buildRecommendationFallbackApps,
  formatUnresolvedRecommendationMessage,
} from "./recommendation-fallback.ts";

test("builds useful fallback cards for curated package IDs", () => {
  const apps = buildRecommendationFallbackApps([
    "firefox",
    "kdePackages.okular",
    "obs-studio",
  ]);

  assert.deepEqual(
    apps.map((app) => app.id),
    ["firefox", "kdePackages.okular", "obs-studio"],
  );
  assert.equal(apps[0].name, "Firefox");
  assert.equal(apps[1].name, "Okular");
  assert.equal(apps[2].name, "OBS Studio");
  assert.ok(apps.every((app) => app.description.length > 0));
  assert.ok(apps.every((app) => app.version === ""));
});

test("does not generate cards for IDs outside the curated allowlist", () => {
  assert.deepEqual(buildRecommendationFallbackApps(["builtins.abort", "unknown-app"]), []);
});

test("describes recommendation IDs that have no fallback metadata", () => {
  assert.equal(
    formatUnresolvedRecommendationMessage(["unknown-app", "other-unknown"]),
    "表示用の情報がないため表示できないアプリ: unknown-app, other-unknown",
  );
  assert.equal(formatUnresolvedRecommendationMessage([]), undefined);
  assert.equal(
    formatUnresolvedRecommendationMessage(["unknown-app", "unknown-app"]),
    "表示用の情報がないため表示できないアプリ: unknown-app",
  );
});

test("provides fallback metadata for corrected Nixpkgs recommendation IDs", () => {
  const ids = [
    "dbeaver-bin",
    "kdePackages.falkon",
    "onlyoffice-desktopeditors",
    "krusader",
  ];
  const apps = buildRecommendationFallbackApps(ids);

  assert.deepEqual(apps.map((app) => app.id), ids);
  assert.deepEqual(apps.map((app) => app.name), [
    "DBeaver",
    "Falkon",
    "ONLYOFFICE",
    "Krusader",
  ]);
});

test("cold start keeps the ranking of supported bundled recommendations", async () => {
  const { readFile } = await import("node:fs/promises");
  const data = JSON.parse(
    await readFile(
      new URL("../../public/data/recommendations.json", import.meta.url),
      "utf8",
    ),
  );
  const ids = data.recommendations.map(({ id }) => id);
  const visible = buildRecommendationFallbackApps(ids).map(({ id }) => id);
  assert.ok(visible.length > 0);
  assert.deepEqual(visible, ids.filter((id) => visible.includes(id)));
});

test("preserves duplicate cards in order and omits empty or unavailable IDs", () => {
  const ids = ["chromium", "", "unknown", "firefox", " ", "chromium"];
  assert.deepEqual(buildRecommendationFallbackApps(ids).map(({ id }) => id),
    ["chromium", "firefox", "chromium"]);
  assert.equal(formatUnresolvedRecommendationMessage(["", " "]), undefined);
});
