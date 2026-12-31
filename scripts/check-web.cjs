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
    await takeover(browser, url, false);
    await takeover(browser, url, true);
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
// The actual wasm game, not a mock controller: opt in through the canvas,
// watch visible card/pile changes, then stop with the real Stop button.
async function takeover(browser, url, portrait) {
  const context = await browser.newContext({
    viewport: portrait ? { width: 390, height: 664 } : { width: 1000, height: 720 },
    isMobile: portrait, hasTouch: portrait, serviceWorkers: "block",
  });
  try {
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    // Optional real endgame archives are intentionally absent in the smoke
    // environment. The built-in learned player works without them.
    await page.route("**/tables.json", route => route.fulfill({ json: [] }));
    await page.addInitScript(() => {
      const random = crypto.getRandomValues.bind(crypto);
      let seed = 41;
      crypto.getRandomValues = values => {
        if (values instanceof Uint32Array && values.length === 1) {
          values[0] = seed++; return values;
        }
        return random(values);
      };
    });
    await page.goto(url);
    await page.waitForFunction(() => document.querySelector("[role=status]")?.hidden);
    const control = page.locator("#takeover-control");
    const canvas = await page.locator("canvas").boundingBox();
    const tap = async (x, y) => {
      if (portrait) await page.touchscreen.tap(x, y); else await page.mouse.click(x, y);
    };
    // The game scales its wide coordinates to the canvas (phone coordinates
    // are already CSS pixels for this 390x664 viewport).
    const scale = Math.min(canvas.width / 1000, canvas.height / 720);
    const world = (x, y) => [canvas.x + (canvas.width - 1000 * scale) / 2 + x * scale,
      canvas.y + (canvas.height - 720 * scale) / 2 + y * scale];
    if (portrait) await tap(195, 625); else await tap(...world(700, 560));
    await page.waitForTimeout(3000);
    assert(await control.isHidden(), "takeover must not start during setup");
    if (portrait) await tap(195, 625); else await tap(...world(710, 682));
    await page.waitForFunction(() => !document.querySelector("#takeover-control").hidden);
    const board = () => page.screenshot({ clip: portrait ? { x: 25, y: 80, width: 340, height: 520 } : { x: 160, y: 115, width: 680, height: 490 } });
    // Only the stock and pile cards, away from text, marks, and any change in
    // button paint. This is a public board change, not just a status label.
    const middle = portrait ? { x: 112, y: 266, width: 165, height: 91 } : (() => {
      const [x, y] = world(424, 316);
      return { x, y, width: 152 * scale, height: 84 * scale };
    })();
    const pile = () => page.screenshot({ clip: middle });
    await page.waitForTimeout(3000); // settle any opening opponent move
    const before = await pile();
    if (portrait) {
      await tap(364, 24);
      await page.waitForTimeout(150);
      await tap(195, 383); // Finish row, below forced Autoplay
    } else await tap(...world(519, 682));
    await page.waitForFunction(() => document.querySelector("#takeover-control").getAttribute("aria-pressed") === "true");
    await page.waitForFunction(() => document.querySelector("#takeover-control").textContent === "Stop · Hard (Neural)", undefined, { timeout: 10000 });
    let changed = false;
    for (let i = 0; i < 10; i++) {
      await page.waitForTimeout(250);
      if (!before.equals(await pile())) { changed = true; break; }
    }
    assert(changed, "takeover must animate a visible move");
    if (portrait) await tap(195, 625); else await tap(...world(519, 682));
    await page.waitForFunction(() => document.querySelector("#takeover-control").getAttribute("aria-pressed") === "false");
    if (!portrait) await page.mouse.move(1, 1);
    // An already-played card and the opponent may finish their animations.
    // No additional player action is allowed after Stop.
    await page.waitForTimeout(4000);
    const stopped = await board();
    await page.waitForTimeout(1400);
    assert(stopped.equals(await board()), "the stopped table must remain stable");
    // The accessible HTML equivalent is keyboard-operable too, consumes
    // exactly one toggle, and restores canvas focus for ordinary keyboard play.
    if (!portrait) {
      await control.focus();
      await page.keyboard.press("Enter");
      await page.waitForFunction(() => document.querySelector("#takeover-control").getAttribute("aria-pressed") === "true");
      assert.equal(await page.evaluate(() => document.activeElement?.id), "glcanvas");
      await page.keyboard.press("Escape");
      await page.waitForFunction(() => document.querySelector("#takeover-control").getAttribute("aria-pressed") === "false");
    }
    assert.deepEqual(errors, []);
    console.log(`takeover start / visible move / Stop passed (${portrait ? "phone" : "wide"})`);
  } finally { await context.close(); }
}
check().catch(error => { console.error(error); process.exitCode = 1; });
