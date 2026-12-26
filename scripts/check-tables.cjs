// Run against a local build with both release files staged. Uses a fresh profile.
const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");

async function check() {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_BIN || "/usr/bin/google-chrome",
    args: ["--enable-unsafe-swiftshader"],
  });
  try {
    // The offline cache would otherwise serve the worker replaced below.
    const page = await browser.newPage({ viewport: { width: 1000, height: 752 }, serviceWorkers: "block" });
    const errors = [];
    const files = [];
    page.on("pageerror", error => errors.push(error.message));
    page.context().on("request", r => {
      if (r.url().endsWith(".packed")) files.push(r.url());
    });
    const url = process.argv[2] || "http://127.0.0.1:8024/";
    const click = async (x, y) => {
      await page.mouse.click(x, y);
      await page.waitForTimeout(200);
    };
    async function deal(x, level = 620) {
      await page.goto(url);
      await page.waitForFunction(() => document.querySelector("p").hidden);
      await click(x, 250);
      await click(level, 420);
      await click(700, 555);
    }
    const status = text => page.locator("summary").filter({ hasText: text }).waitFor();
    await deal(450, 435);
    assert.equal(files.length, 0);
    await page.context().route("**/*.packed", route => route.abort(), { times: 1 });
    await click(660, 42);
    await status(/failed|error/i);
    await page.click("summary");
    await page.getByRole("button", { name: "Retry" }).click();
    await status("Standard endgame · Active");
    await deal(610);
    await status("House endgame · Active");
    assert.equal(files.length, 3);
    for (const [x, name] of [[450, "Standard"], [610, "House"]]) {
      await deal(x);
      await status(name + " endgame · Active");
      assert.equal(files.length, 3);
    }
    await page.click("summary");
    for (const row of await page.locator("#tables section").all()) {
      await row.getByText("Remove").click();
      await row.getByText("Not installed").waitFor();
    }
    // Chromium quota overrides do not reliably propagate to dedicated workers.
    await page.context().route("**/table-worker.js", async route => {
      const response = await route.fetch();
      const body = "navigator.storage.estimate = async () => ({quota: 1024, usage: 0});\n" + await response.text();
      await route.fulfill({ response, body });
    });
    await deal(450);
    await status("Storage full");
    await click(700, 685); // Play remains available.
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
}
check().catch(error => { console.error(error); process.exitCode = 1; });
