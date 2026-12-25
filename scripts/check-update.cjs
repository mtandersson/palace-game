// Installs one version, publishes another and checks how open pages take it.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".json": "application/json" };

async function check() {
  const worker = fs.readFileSync("target/web/sw.js", "utf8");
  let release = 1;
  const server = http.createServer((request, response) => {
    const name = path.basename(new URL(request.url, "http://localhost").pathname) || "index.html";
    const file = path.join("target/web", name);
    if (!fs.existsSync(file)) return response.writeHead(404).end();
    response.setHeader("Content-Type", types[path.extname(name)] || "application/octet-stream");
    // Only the version differs, which is enough for a new worker and cache.
    response.end(name === "sw.js" ? worker.replace(/VERSION = "/, `$&${release}-`) : fs.readFileSync(file));
  }).listen(0, "127.0.0.1");
  await new Promise(resolve => server.once("listening", resolve));
  const url = `http://127.0.0.1:${server.address().port}/`;
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN || "/usr/bin/google-chrome",
    args: ["--enable-unsafe-swiftshader"],
  });
  const context = await browser.newContext({
    viewport: { width: 390, height: 664 }, isMobile: true, hasTouch: true,
  });
  // Drawing every frame without a GPU starves the browser's update check.
  await context.addInitScript(() => {
    const draw = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = callback => setTimeout(() => draw(callback), 100);
  });
  try {
    const versions = page => page.evaluate(async () =>
      (await caches.keys()).map(key => key.split(":").at(-1).split("-")[0]).join());
    const until = async (page, version) => {
      for (let i = 0; i < 100; i++) {
        // The page reloads while it switches.
        if (await versions(page).catch(() => "") === version) return;
        await page.waitForTimeout(100);
      }
      assert.fail(`expected version ${version}, found ${await versions(page)}`);
    };
    const open = async () => {
      const page = await context.newPage();
      await page.goto(url);
      await page.waitForFunction(() => document.querySelector("p").hidden);
      return page;
    };
    const look = page => page.evaluate(() => { document.dispatchEvent(new Event("visibilitychange")); });
    const button = page => page.locator("#update");

    const page = await open();
    await until(page, "1");
    await page.waitForFunction(() => navigator.serviceWorker.ready.then(r => r.active.state === "activated"));

    // Untouched: a launch moves to the new version by itself.
    await page.reload();
    release = 2;
    await page.reload();
    await until(page, "2");

    // In a game: offer the update and leave the game alone.
    await page.waitForFunction(() => document.querySelector("p").hidden && navigator.serviceWorker.controller);
    await page.touchscreen.tap(195, 625);
    release = 3;
    await look(page);
    await button(page).waitFor();
    await page.waitForTimeout(500);
    assert(await button(page).isVisible());
    await button(page).tap();
    await until(page, "3");
    await page.waitForFunction(() => document.querySelector("p").hidden);
    assert(await button(page).isHidden());

    // Two windows keep the version they both use until they close.
    const other = await open();
    release = 4;
    await look(page);
    await until(page, "3,4");
    await page.waitForTimeout(500);
    assert.equal(await versions(page), "3,4");
    await page.close();
    await other.goto("about:blank");
    await until(await open(), "4");
  } finally {
    await browser.close();
    server.close();
  }
}
check().catch(error => { console.error(error); process.exitCode = 1; });
