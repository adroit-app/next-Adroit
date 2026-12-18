// Checks where the tree's rows open, by click, key and menu, in a real browser.
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chromium } from "playwright";

const browser = await chromium.launch({ args: ["--allow-file-access-from-files"] });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const base = pathToFileURL(resolve("dist/storybook/iframe.html"));
  const rows = page.locator(".list-rows:not(.sidebar-inbox) > a.session[data-key]");
  const row = (id: string) =>
    page.locator(`.list-rows:not(.sidebar-inbox) > [data-key="session:${id}"]`);
  const shows = async (expected: string, why: string) =>
    assert.equal(await page.locator(".layout-shown").textContent(), expected, why);
  const open = async () => {
    await page.goto(`${base}?id=tree-open--from-the-tree&viewMode=story&globals=theme:light`);
    await page.getByLabel("Fixture input").waitFor();
    await rows.nth(2).waitFor();
  };
  await open();
  const [a, b, c] = (await rows.evaluateAll((all) =>
    all.map((one) => (one as HTMLElement).dataset.key?.slice("session:".length)),
  )) as [string, string, string];

  await row(a).click();
  await shows(`*${a}`, "a click replaces the draft left empty");
  await row(b).click({ modifiers: ["Shift"] });
  await shows(`${a} *${b}`, "a click with Shift opens a tab");
  assert.equal(page.context().pages().length, 1, "the browser opens no window of its own");
  assert.equal(
    await page.evaluate(() => getSelection()?.toString()),
    "",
    "a click with Shift selects no text",
  );
  await row(c).click();
  await shows(`${a} *${c}`, "a click replaces the tab shown alone");
  await row(a).click();
  await shows(`*${a} ${c}`, "what is shown already is selected");

  await row(b).focus();
  await page.keyboard.press("Enter");
  await shows(`*${b} ${c}`, "Enter replaces the tab shown");
  await row(a).focus();
  await page.keyboard.press("Shift+Enter");
  await shows(`${b} *${a} ${c}`, "Shift+Enter opens a tab beside it");

  await open();
  await row(a).click();
  await row(b).click({ button: "right" });
  await page.getByText("Open in new tab", { exact: true }).click();
  await shows(`${a} *${b}`, "the row's menu opens a tab");

  await open();
  await page.getByLabel("Fixture input").fill("not yet sent");
  await row(a).click();
  await shows(`draft *${a}`, "a draft with an unsent prompt is kept");
  console.log("Opening from the tree checks passed");
} finally {
  await browser.close();
}
