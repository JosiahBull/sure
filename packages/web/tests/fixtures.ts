import { test as base, expect, type Locator, type Page } from "@playwright/test";

import { DEMO_NOW } from "./demo-date";

/**
 * The suite's `test`, with the page's clock fixed to the same instant the demo data is
 * seeded against (see demo-date.ts for why both are needed).
 *
 * `setFixedTime` — not `install()` — because only `Date` needs to lie: timers still have
 * to run for the number tweens and CSS transitions to settle, or every screenshot would
 * catch the app mid-animation.
 */
export const test = base.extend({
  page: async ({ page }, use) => {
    await page.clock.setFixedTime(DEMO_NOW);
    await use(page);
  },
});

export { expect };

/**
 * Open an account's own sheet on Settings › Accounts by tapping its row, as a person would.
 * The page must already be showing. Returns the sheet; what the account offers (Transactions,
 * its panel, Edit details, Delete account, the net-worth switch) is all inside it.
 */
export async function openAccount(page: Page, name: string) {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  await page.getByRole("button", { name: new RegExp(`^${escaped}, `) }).click();
  const sheet = page.getByRole("dialog", { name, exact: true });
  await settled(sheet);
  return sheet;
}

/** Open an account's panel (Holdings, Import, Value or Equity) from its sheet. Returns it. */
export async function openAccountPanel(page: Page, name: string, label: string) {
  const sheet = await openAccount(page, name);
  await sheet.getByRole("button", { name: label, exact: true }).click();
  const panel = page.getByRole("dialog", { name: `${name} · ${label}`, exact: true });
  await settled(panel);
  return panel;
}

/** A sheet slides up as it opens; geometry read mid-slide moves between two reads. */
async function settled(sheet: Locator) {
  await expect(sheet).toBeVisible();
  await sheet.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
}
