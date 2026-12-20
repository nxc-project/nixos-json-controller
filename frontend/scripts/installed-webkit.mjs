// After pnpm build, run WebKitWebDriver --port=9516 on a test display, then
// node scripts/installed-webkit.mjs [existing screenshot directory].
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { setTimeout as delay } from "node:timers/promises";

function fixture() {
  const root = "/etc/nixos",
    configuration = "laptop",
    file = root + "/apps.nix";
  const app = (id, name, active, blocked = null) => ({
    id,
    name,
    configured: true,
    active,
    files: [file],
    binaries: active ? ["/run/current-system/sw/bin/" + id] : [],
    blocked,
    removal: blocked
      ? null
      : {
          id,
          file,
          root,
          configuration,
          revision: "fixture",
          output: "fixture",
        },
  });
  const inventory = {
    root,
    configuration,
    discovery: "/home/demo/.config/nxc/discovery.json",
    apps: [
      app("firefox", "Firefox", true),
      app("vlc", "VLC", false),
      {
        ...app("git", "Git", true, "複数の宣言があるため削除できません"),
        files: [file, root + "/tools.nix"],
      },
      app("gimp", "GIMP", null, "状態を取得できないため削除できません"),
    ],
  };
  window.commands = [];
  window.__TAURI_INTERNALS__ = {
    async invoke(cmd, args) {
      window.commands.push([cmd, args]);
      switch (cmd) {
        case "list_installed":
          if (window.mode === "offline") throw Error("offline");
          if (window.mode === "empty") return { ...inventory, apps: [] };
          if (window.mode === "missing")
            return {
              ...inventory,
              apps: [],
              root: null,
              configuration: null,
              error: "未設定です。nxc discover を実行してください。",
            };
          return structuredClone(inventory);
        case "sudo_available":
          return true;
        case "remove_app":
          await new Promise((resolve) => setTimeout(resolve, 250));
          if (window.mode === "fail") throw Error("mock rebuild failed");
          inventory.apps = inventory.apps.filter(
            (a) => a.id !== args.confirmed.id,
          );
          if (window.mode === "lost") window.mode = "offline";
          return;
        case "get_app_state":
          return { name: args.package, configured: false, active: false };
        case "get_icon_candidates":
          return [];
        case "refresh_local_icon_cache":
          return;
        default:
          throw Error(cmd);
      }
    },
  };
}

const html = readFileSync("dist/index.html", "utf8").replace(
  "<head>",
  `<head><script>(${fixture})();</script>`,
);
const server = createServer((req, res) => {
  if (/^\/assets\/[\w.-]+$/.test(req.url)) {
    res.setHeader(
      "Content-Type",
      req.url.endsWith(".js")
        ? "text/javascript"
        : req.url.endsWith(".css")
          ? "text/css"
          : req.url.endsWith(".svg")
            ? "image/svg+xml"
            : "font/woff2",
    );
    res.end(readFileSync("dist" + req.url));
    return;
  }
  res.setHeader(
    "Content-Security-Policy",
    "default-src 'self'; img-src 'self' data:; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
  );
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(html);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
let session = "";
async function request(path, body, method = "POST") {
  const response = await fetch(
    "http://127.0.0.1:9516/session" + session + path,
    {
      method,
      body: JSON.stringify(body),
      headers: { "Content-Type": "application/json" },
    },
  );
  const { value } = await response.json();
  if (!response.ok) throw Error(JSON.stringify(value));
  return value;
}
const run = (script) => request("/execute/sync", { script, args: [] });
async function waitFor(condition) {
  for (let n = 0; n < 80; n++) {
    if (await run("return " + condition)) return;
    await delay(60);
  }
  throw Error(condition + "\n" + (await run("return document.body.innerText")));
}
const visible = (text) =>
  waitFor(`document.body.innerText.includes("${text}")`);
async function click(text) {
  const button = `[...document.querySelectorAll("button")].find(b=>b.innerText.trim()==="${text}"&&!b.disabled)`;
  await waitFor(button + "!=null");
  await run(button + ".click()");
}
async function capture(name) {
  if (process.argv[2])
    writeFileSync(
      process.argv[2] + "/" + name + ".png",
      Buffer.from(await request("/screenshot", undefined, "GET"), "base64"),
    );
}
try {
  session =
    "/" +
    (
      await request("", {
        capabilities: { alwaysMatch: { browserName: "MiniBrowser" } },
      })
    ).sessionId;
  await request("/window/rect", { width: 1280, height: 960, x: 0, y: 0 });
  await request("/url", {
    url: "http://127.0.0.1:" + server.address().port + "/installed",
  });
  await visible("システム：未反映");
  await visible("システム：不明");
  assert.equal(
    await run("return document.querySelectorAll('nav a').length"),
    2,
  );
  assert.equal(
    await run("return document.querySelectorAll('li button').length"),
    2,
  );
  await run("document.querySelector('summary').click()");
  await visible("/run/current-system/sw/bin/firefox");
  await capture("installed");
  await click("削除");
  await visible("削除を確定");
  assert.match(
    await run("return document.querySelector('dialog').innerText"),
    /\/etc\/nixos\/apps.nix/,
  );
  await capture("confirmation");
  await click("キャンセル");
  await visible("キャンセルしました");
  assert.equal(
    await run("return commands.filter(([c])=>c==='remove_app').length"),
    0,
  );
  for (const [mode, result] of [
    ["fail", "mock rebuild failed"],
    ["ok", "firefox を削除しました"],
    ["lost", "一覧の取得に失敗"],
  ]) {
    await run(`window.mode="${mode}"`);
    await click("削除");
    await click("削除を確定");
    await visible("削除・再構築中");
    await visible(result);
    if (mode === "ok")
      await waitFor(
        "!document.querySelector('li')?.innerText.includes('Firefox') && document.querySelector('li')?.innerText.includes('VLC')",
      );
  }
  await run('window.mode="ok"');
  await click("再読み込み");
  await visible("2 件");
  assert.deepEqual(
    await run(
      "return commands.filter(([c])=>c==='remove_app').map(([,a])=>a.confirmed.id)",
    ),
    ["firefox", "firefox", "vlc"],
  );
  assert.equal(
    await run("return commands.filter(([c])=>c==='get_app_state').length"),
    3,
  );
  await run('window.mode="empty"');
  await click("再読み込み");
  await visible("登録されたアプリはありません");
  await run('window.mode="missing"');
  await click("再読み込み");
  await visible("nxc discover");
  assert.equal(
    await run("return document.querySelectorAll('li button').length"),
    0,
  );
  console.log("Installed WebKit checks passed");
} finally {
  if (session) await request("", undefined, "DELETE");
  server.close();
}
