// Use a disposable browser profile. The optional tables test requires staged data.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");

async function check() {
  const url = process.argv[2] || "http://127.0.0.1:8023/palace-game/";
  const tables = process.argv.includes("--tables");
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN || "/usr/bin/google-chrome",
    args: ["--enable-unsafe-swiftshader"],
  });
  const errors = [];
  try {
    const context = await browser.newContext({ viewport: { width: 1000, height: 752 } });
    async function open() {
      const page = await context.newPage();
      page.on("pageerror", e => errors.push(e.message));
      await page.goto(url);
      await page.waitForFunction(() => document.querySelector("p").hidden);
      await page.getByText("Ready offline").waitFor();
      return page;
    }
    const first = await open();
    const cdp = await context.newCDPSession(first);
    const { manifest } = await cdp.send("Page.getAppManifest");
    assert.equal(manifest.scope, url);
    assert.equal(manifest.startUrl, url);
    assert.equal(manifest.id, url);
    const files = await first.evaluate(async () => {
      const cache = await caches.open((await caches.keys())[0]);
      return (await cache.keys()).map(request => request.url);
    });
    assert(files.includes(url + "palace.wasm"));
    assert(!files.some(name => name.endsWith(".packed")));
    await first.close();
    for (const offline of tables ? [false, true] : [true]) {
      await context.setOffline(offline);
      for (const house of [false, true]) {
        const page = await open();
        assert(await page.evaluate(() => !!navigator.serviceWorker.controller));
        const click = async (x, y) => {
          await page.mouse.click(x, y);
          await page.waitForTimeout(200);
        };
        await click(house ? 610 : 450, 250);
        await click(house ? 735 : 630, 420);
        const centre = () => page.screenshot({ clip: { x: 360, y: 210, width: 280, height: 230 } });
        const menu = await centre();
        await click(700, 555);
        if (tables) await page.locator("summary").filter({
          hasText: (house ? "House" : "Standard") + " endgame · Active"
        }).waitFor();
        await page.waitForTimeout(2400);
        const setup = await centre();
        assert(!menu.equals(setup), "Deal failed");
        // House deals can keep the computer arranging cards for several seconds, so
        // press Start game until the "Before we start" heading is gone.
        const heading = () => page.screenshot({ clip: { x: 70, y: 320, width: 250, height: 35 } });
        const before = await heading();
        let started = false;
        for (let i = 0; i < 10 && !started; i++) {
          await click(700, 685);
          await page.mouse.move(10, 10);
          await page.waitForTimeout(1500);
          started = !before.equals(await heading());
        }
        assert(started, "Play did not start");
        await page.close();
      }
    }
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
}
check().catch(error => { console.error(error); process.exitCode = 1; });
