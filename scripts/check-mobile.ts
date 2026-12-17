// Phone geometry and touch navigation, opened from static files in a VM.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { chromium } from "playwright";

const browser = await chromium.launch({ args: ["--allow-file-access-from-files"] });
try {
  await mkdir("dist/shots", { recursive: true });
  const page = await browser.newPage({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  const base = pathToFileURL(resolve("dist/storybook/iframe.html"));
  await page.goto(`${base}?id=page--session-with-overview&viewMode=story&globals=theme:light`);
  await page.waitForSelector("adroit-chat");
  assert.equal(
    await page.locator(".sidebar").isVisible(),
    false,
    "the tree must not cover a phone's conversation on opening",
  );
  assert.equal(
    await page.locator(".details").isVisible(),
    false,
    "Details must not cover a phone's conversation on opening",
  );
  const tree = page.getByRole("button", { name: "Show or hide the tree", exact: true });
  const details = page.getByRole("button", { name: "Show or hide the details", exact: true });
  for (const control of [
    tree,
    details,
    page.getByRole("link", { name: "Settings", exact: true }),
  ]) {
    const box = await control.boundingBox();
    assert.ok(
      box && box.width >= 44 && box.height >= 44,
      "header touch targets must be at least 44px",
    );
  }
  await page.screenshot({ path: "dist/shots/mobile-conversation.png" });
  await tree.tap();
  assert.equal(await page.locator(".sidebar").isVisible(), true);
  assert.equal(await page.locator(".details").isVisible(), false);
  await page.screenshot({ path: "dist/shots/mobile-sessions.png" });
  await details.tap();
  assert.equal(await page.locator(".sidebar").isVisible(), false);
  assert.equal(await page.locator(".details").isVisible(), true);
  await page.screenshot({ path: "dist/shots/mobile-details.png" });
  const scrim = page.getByRole("button", { name: "Close side panel", exact: true });
  await scrim.tap({ position: { x: 8, y: 80 } });
  assert.equal(await page.locator(".details").isVisible(), false);
  await page.evaluate(() => {
    const root = document.documentElement;
    root.style.setProperty("--safe-top", "47px");
    root.style.setProperty("--safe-bottom", "34px");
    root.style.setProperty("--safe-left", "0px");
    root.style.setProperty("--safe-right", "0px");
  });
  const header = await page.locator(".header").boundingBox();
  assert.ok(header && header.y >= 47, "the header must clear the status bar");
  const body = await page.locator(".app-body").boundingBox();
  assert.ok(body && body.y + body.height <= 844 - 34, "the content must clear the home indicator");
  await page.screenshot({ path: "dist/shots/mobile-safe-area.png" });
  await page.evaluate(() => {
    const viewport = window.visualViewport;
    if (!viewport) throw new Error("missing visual viewport");
    Object.defineProperty(viewport, "height", { value: 420, configurable: true });
    Object.defineProperty(viewport, "offsetTop", { value: 24, configurable: true });
    viewport.dispatchEvent(new Event("resize"));
  });
  const composer = await page.locator("adroit-chat .composer").boundingBox();
  assert.ok(
    composer && composer.y + composer.height <= 444 - 34,
    "the composer must stay above the keyboard and home indicator",
  );
  await page.screenshot({ path: "dist/shots/mobile-keyboard.png" });
  await page.evaluate(() => {
    if (!window.visualViewport) return;
    Reflect.deleteProperty(window.visualViewport, "height");
    Reflect.deleteProperty(window.visualViewport, "offsetTop");
    window.visualViewport.dispatchEvent(new Event("resize"));
  });
  await page.setViewportSize({ width: 844, height: 390 });
  await page.evaluate(() => {
    document.documentElement.style.setProperty("--safe-left", "47px");
    document.documentElement.style.setProperty("--safe-right", "47px");
    document.documentElement.style.setProperty("--safe-top", "0px");
    document.documentElement.style.setProperty("--safe-bottom", "21px");
  });
  const landscape = await page.locator(".header").boundingBox();
  assert.ok(
    landscape && landscape.x >= 47 && landscape.x + landscape.width <= 797,
    "landscape controls must clear both cutouts",
  );
  for (const width of [320, 390, 760, 1280]) {
    await page.setViewportSize({ width, height: 844 });
    await page.goto(`${base}?id=page--settings-details-panel&viewMode=story&globals=theme:light`);
    await page.waitForSelector('[data-key="card-machine"]');
    assert.equal(
      await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
      true,
      `settings must not overflow at ${width}px`,
    );
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`${base}?id=page--settings-details-panel&viewMode=story&globals=theme:light`);
  await page.locator('[data-key="card-usage"]').tap();
  assert.equal(
    await page.locator('.dl-area[data-slot="0"] [data-key="slot-usage"]').count(),
    1,
    "a phone can place a component by tapping instead of dragging or pressing Enter",
  );
  await page.setViewportSize({ width: 1280, height: 844 });
  await page.goto(`${base}?id=page--session-with-overview&viewMode=story&globals=theme:light`);
  await page.waitForSelector("adroit-chat");
  await tree.tap();
  assert.equal(await page.locator(".sidebar").isVisible(), false);
  assert.equal(await page.locator(".details").isVisible(), true);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator(".details").waitFor({ state: "hidden" });
  await tree.tap();
  assert.equal(await page.locator(".sidebar").isVisible(), true);
  await page.setViewportSize({ width: 1280, height: 844 });
  await page.locator(".sidebar").waitFor({ state: "hidden" });
  assert.equal(
    await page.locator(".sidebar").isVisible(),
    false,
    "phone choices must not replace the desktop's hidden tree",
  );
  assert.equal(
    await page.locator(".details").isVisible(),
    true,
    "returning wide restores the desktop's Details panel",
  );
  const overlayFailures: string[] = [];
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`${base}?id=screens--choosing-a-folder&viewMode=story&globals=theme:light`);
  await page.waitForSelector("dialog[open]");
  await page.evaluate(() => {
    document.documentElement.style.setProperty("--safe-top", "47px");
    document.documentElement.style.setProperty("--safe-bottom", "34px");
    const viewport = window.visualViewport;
    if (!viewport) throw new Error("missing visual viewport");
    Object.defineProperty(viewport, "height", { value: 420, configurable: true });
    viewport.dispatchEvent(new Event("resize"));
  });
  const dialog = await page.locator("dialog[open]").boundingBox();
  console.log({ dialog });
  if (!dialog || dialog.y < 47 || dialog.y + dialog.height > 386)
    overlayFailures.push("the folder dialog must stay above the keyboard");
  await page.goto(`${base}?id=screens--phone-session-menu&viewMode=story&globals=theme:light`);
  await page.getByRole("button", { name: "Session menu", exact: true }).waitFor();
  await page.evaluate(() => {
    document.documentElement.style.setProperty("--safe-top", "47px");
    document.documentElement.style.setProperty("--safe-bottom", "34px");
  });
  await page.getByRole("button", { name: "Session menu", exact: true }).tap();
  const menu = await page.locator(".context-menu").boundingBox();
  console.log({ menu });
  if (!menu || menu.y < 47 || menu.y + menu.height > 810)
    overlayFailures.push("the window menu must stay within the safe area");
  assert.deepEqual(overlayFailures, []);
  console.log("Phone navigation, touch targets and safe-area checks passed");
} finally {
  await browser.close();
}
