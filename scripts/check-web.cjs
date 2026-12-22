const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");

async function check() {
  const url = process.argv[2] || "http://127.0.0.1:8023/palace-game/";
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN || "/usr/bin/google-chrome",
    args: ["--enable-unsafe-swiftshader"],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1000, height: 720 } });
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.on("response", r => {
      if (r.status() >= 400) errors.push(r.url());
    });
    page.on("requestfailed", r => errors.push(r.url()));
    await page.goto(url);
    for (const reload of [false, true]) {
      if (reload) await page.reload();
      await page.waitForFunction(() => document.querySelector("[role=status]")?.hidden);
      await page.waitForFunction(() => performance.getEntriesByType("resource")
        .some(r => r.name === new URL("./palace.wasm", location.href).href));
      // Compare the centre of the menu to the dealt table, away from hover effects.
      const centre = () => page.screenshot({ clip: { x: 360, y: 210, width: 280, height: 230 } });
      await page.waitForTimeout(500);
      const menu = await centre();
      await page.mouse.click(450, 250); // Standard
      await page.waitForTimeout(200);
      const standard = await centre();
      assert(!menu.equals(standard), "rules selector did not respond");
      await page.mouse.click(700, 560); // Deal cards
      await page.mouse.move(10, 10);
      await page.waitForTimeout(2000);
      assert(!standard.equals(await centre()), "deal did not change the board");
      assert.deepEqual(errors, []);
    }
  } finally {
    await browser.close();
  }
}
check().catch(error => { console.error(error); process.exitCode = 1; });
