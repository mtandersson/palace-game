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
    await phone(browser, url);
  } finally {
    await browser.close();
  }
}

// An upright phone: deal, start, then raise a card and take it back by touch.
async function phone(browser, url) {
  const context = await browser.newContext({
    viewport: { width: 390, height: 664 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true,
  });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.goto(url);
  await page.waitForFunction(() => document.querySelector("[role=status]")?.hidden);
  await page.waitForTimeout(500);
  const size = await page.evaluate(() => {
    const { width, height } = document.querySelector("canvas").getBoundingClientRect();
    return [width, height, document.documentElement.scrollWidth];
  });
  assert.deepEqual(size, [390, 664, 390], "the table does not fill the phone");
  const table = () => page.screenshot();
  const tap = async (x, y, wait) => {
    await page.touchscreen.tap(x, y);
    await page.waitForTimeout(wait);
  };
  const menu = await table();
  await tap(195, 625, 3000); // Deal cards
  const dealt = await table();
  assert(!menu.equals(dealt), "deal did not respond to touch");
  await tap(364, 24, 300); // Menu
  assert(!dealt.equals(await table()), "the menu did not open");
  await tap(195, 100, 300); // Outside the sheet
  assert(dealt.equals(await table()), "the menu did not close");
  await tap(195, 530, 300); // Middle card in the hand
  assert(!dealt.equals(await table()), "the card did not rise");
  assert.deepEqual(errors, []);
  await context.close();
}
check().catch(error => { console.error(error); process.exitCode = 1; });
