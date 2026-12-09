import { type Page } from "@playwright/test";

import { test, expect, openAccount } from "./fixtures";

async function goto(page: Page, route: string) {
  await page.goto(`/#${route}`);
  await page.waitForLoadState("networkidle");
}

// These tests never actually delete a seeded account (cancel / blocked paths only), so the
// shared demo database is left intact for the other specs.

test("deleting an account asks for confirmation first, and Cancel keeps it", async ({ page }) => {
  await goto(page, "/settings/accounts");
  const sheet = await openAccount(page, "Sharesies (US)");
  await sheet.getByRole("button", { name: "Delete account" }).click();

  // A confirmation, not an instant delete.
  const confirm = page.getByRole("dialog", { name: "Delete account?" });
  await expect(confirm).toContainText("will be removed permanently");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toHaveCount(0);
  await expect(page.locator(".acct", { hasText: "Sharesies (US)" })).toBeVisible();
});

test("an asset with secured debts is blocked from deletion, naming the debts", async ({ page }) => {
  await goto(page, "/settings/accounts");
  const sheet = await openAccount(page, "Family Home");
  await sheet.getByRole("button", { name: "Delete account" }).click();
  const confirm = page.getByRole("dialog", { name: "Delete account?" });
  await confirm.getByRole("button", { name: "Delete", exact: true }).click();

  const banner = confirm.locator(".error-banner");
  await expect(banner).toContainText("Unlink or delete the debt secured against this account first");
  await expect(banner).toContainText("Home Loan"); // the secured debt is named
  await expect(page.locator(".acct", { hasText: "Family Home" })).toBeVisible();
});

test("Institution shows for banks but not shares (which use a broker)", async ({ page }) => {
  await goto(page, "/settings/accounts");
  // Shares: a broker/platform field is prominent. Institution is still offered — every kind
  // does, see `offersInstitution` — but it isn't identifying for a share holding (the broker
  // is), so it's tucked inside the collapsed "Additional details" disclosure rather than left
  // out of the form entirely.
  await (await openAccount(page, "Sharesies (US)")).getByRole("button", { name: "Edit details" }).click();
  const editor = page.getByRole("dialog", { name: "Edit account" });
  await expect(editor.getByLabel("Broker / platform")).toBeVisible();
  await expect(editor.getByLabel("Institution", { exact: true })).not.toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor).toHaveCount(0);
  // Bank: Institution is prominent, in the main row.
  await (await openAccount(page, "Everyday")).getByRole("button", { name: "Edit details" }).click();
  await expect(editor.getByLabel("Institution", { exact: true })).toBeVisible();
});

test("an account's Transactions line jumps to its filtered transactions", async ({ page }) => {
  await goto(page, "/settings/accounts");
  await (await openAccount(page, "Everyday")).getByRole("button", { name: "Transactions" }).click();

  // Not anchored at the account: the period is written into the URL too, and an account
  // deep-link is exactly the case that widens it — "show me this account" means all of it, not
  // whatever slice happened to be selected. The URL recording that is the point of the feature,
  // so assert it rather than tolerate it.
  await expect(page).toHaveURL(/#\/transactions\?account=\d+/);
  await expect(page).toHaveURL(/range=all/);
  await expect(page.getByRole("heading", { name: "Transactions" })).toBeVisible();

  // The account/category/type selects now live in a dropdown behind the Filter button,
  // so open it to read what the deep-link preselected.
  await page.getByRole("button", { name: "Filter", exact: true }).click();
  const accountFilter = page.getByLabel("Filter by account");
  await expect(accountFilter).not.toHaveValue(""); // not "All accounts"
  const selectedLabel = await accountFilter.locator("option:checked").textContent();
  expect(selectedLabel).toBe("Everyday");
  // Dismiss it again — the panel is a dropdown and would cover the rows asserted below.
  await page.keyboard.press("Escape");

  // Every visible row belongs to the filtered account — not a mix. The default
  // (date-sorted) view groups rows by day as ".tx-row" divs, not a <table>, and the row's
  // secondary line reads "[merchant • ]account", so the part after the last bullet is the
  // account name (the day-grouped view leaves the date to the group header).
  const subLines = page.locator(".tx-row .tx-sub");
  await expect(subLines.first()).toBeVisible();
  const distinctAccounts = new Set(
    (await subLines.allTextContents()).map((t) => t.split("•").pop()!.trim()),
  );
  expect([...distinctAccounts]).toEqual(["Everyday"]);
});

test("tapping an account opens its menu in place, and Edit and Delete stay on the page", async ({
  page,
}) => {
  await goto(page, "/settings/accounts");
  const sheet = await openAccount(page, "Everyday");
  await expect(page).toHaveURL(/#\/settings\/accounts$/);
  await sheet.getByRole("button", { name: "Edit details" }).click();
  await expect(page.getByRole("dialog", { name: "Edit account" })).toBeVisible();
  await expect(page).toHaveURL(/#\/settings\/accounts$/);
  await page.keyboard.press("Escape");

  await (await openAccount(page, "Everyday")).getByRole("button", { name: "Delete account" }).click();
  await expect(page.getByRole("dialog", { name: "Delete account?" })).toBeVisible();
  await expect(page).toHaveURL(/#\/settings\/accounts$/);
  await page.getByRole("dialog", { name: "Delete account?" }).getByRole("button", { name: "Cancel" }).click();
});

/**
 * The toggle and the "Net worth" figure sit inches apart on this page, and the figure comes
 * from a different report than the net-worth chart does. Assert they move together, or the
 * switch reads as broken.
 *
 * Restores the account afterwards: this spec shares the seeded database with every other one.
 */
test("excluding an account drops it out of the Net worth figure, but keeps it listed", async ({
  page,
}) => {
  await goto(page, "/settings/accounts");
  const header = page.locator(".muted", { hasText: "Net worth" });
  const figure = async () =>
    Number((await header.locator("strong").innerText()).replace(/[^0-9.-]/g, ""));

  const row = page.locator(".acct", { hasText: "Family Home" });
  const before = await figure();
  const sheet = await openAccount(page, "Family Home");
  // The input is `opacity: 0` behind its track, so click the label — which is what a person
  // does anyway. Assertions still read the checkbox, since that is the state that matters.
  const toggle = sheet.getByRole("checkbox", { name: "Count Family Home toward net worth" });
  const label = sheet.locator("label.menu-switch");
  await expect(toggle).toBeChecked();

  await label.click();
  await expect(toggle).not.toBeChecked();
  await expect(row.getByText("not in net worth")).toBeVisible();
  // Still listed, with its balance — hiding an account is what archiving is for.
  //
  // $820,000 valued six months before DEMO_TODAY, plus the seven monthly steps of the 3%/yr
  // "Home appreciation" cron between its start (2026-01-01) and DEMO_TODAY. Stable only
  // because seed.mjs now runs that cron with `?to=` — left to default it caught up to the
  // *server's* clock, and this figure grew by a step on the 1st of every real month.
  await expect(row).toContainText("834,261");
  // It left the total by exactly its own value.
  await expect.poll(async () => before - (await figure())).toBeCloseTo(834_261.56, 1);

  await label.click();
  await expect(toggle).toBeChecked();
  await expect(row.getByText("not in net worth")).toHaveCount(0);
  await expect.poll(figure).toBe(before);
});

test("the account list is a plain list: each row is one tap target and fits a small phone", async ({
  page,
}) => {
  // It used to carry a switch and three buttons per row, laid out as a wrapping flex line, so a
  // long name decided where the balance went and the switch could land on the badges.
  await page.setViewportSize({ width: 320, height: 874 });
  await goto(page, "/settings/accounts");
  const rows = await page.locator(".acct").evaluateAll((els) =>
    els.map((row) => {
      const right = row.getBoundingClientRect().right;
      const name = row.querySelector(".name")!;
      return {
        name: name.textContent!.trim(),
        // The row's own tap target, and nothing else to hit inside it.
        controls: row.querySelectorAll("button, input, select, a").length,
        balanceBesideName:
          Math.abs(row.querySelector(".value")!.getBoundingClientRect().top - name.getBoundingClientRect().top) < 4,
        nameCut: name.scrollWidth > name.clientWidth,
        overflows: [...row.querySelectorAll("*")].some((el) => {
          const b = el.getBoundingClientRect();
          return b.width > 0 && b.right > right + 0.5;
        }),
      };
    }),
  );
  expect(rows.length).toBeGreaterThan(5);
  for (const r of rows) {
    expect(r, r.name).toMatchObject({ controls: 1, balanceBesideName: true, nameCut: false, overflows: false });
  }
});

test("an account row swipes to reveal Edit and Delete, as a transaction does", async ({ page }) => {
  await goto(page, "/settings/accounts");
  const row = page.locator(".acct", { hasText: "Savings" });
  const box = (await row.boundingBox())!;
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width - 30, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width - 190, y, { steps: 8 });
  await page.mouse.up();

  // Revealed, and the swipe did not also count as a tap that opens the account.
  const del = page.getByRole("button", { name: "Delete", exact: true });
  await expect(del).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit", exact: true })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await del.click();
  const confirm = page.getByRole("dialog", { name: "Delete account?" });
  await expect(confirm).toContainText("Savings");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toHaveCount(0);
  await expect(row).toBeVisible();
});
