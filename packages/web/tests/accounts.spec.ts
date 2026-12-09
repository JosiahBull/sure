import { type Page } from "@playwright/test";

import { test, expect } from "./fixtures";

async function goto(page: Page, route: string) {
  await page.goto(`/#${route}`);
  await page.waitForLoadState("networkidle");
}

// These tests never actually delete a seeded account (cancel / blocked paths only), so the
// shared demo database is left intact for the other specs.

test("deleting an account asks for confirmation first, and Cancel keeps it", async ({ page }) => {
  await goto(page, "/settings/accounts");
  const row = page.locator(".acct", { hasText: "Sharesies (US)" });
  await row.getByRole("button", { name: "Delete Sharesies (US)" }).click();

  await expect(page.getByText(/This can't be undone/)).toBeVisible(); // confirmation, not an instant delete
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByText(/This can't be undone/)).toHaveCount(0);
  await expect(page.locator(".acct", { hasText: "Sharesies (US)" })).toBeVisible();
});

test("an asset with secured debts is blocked from deletion, naming the debts", async ({ page }) => {
  await goto(page, "/settings/accounts");
  const row = page.locator(".acct", { hasText: "Family Home" });
  await row.getByRole("button", { name: "Delete Family Home" }).click();
  await page.getByRole("button", { name: "Delete", exact: true }).click();

  const banner = page.locator(".confirm .error-banner");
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
  await page.locator(".acct", { hasText: "Sharesies (US)" }).getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Broker / platform")).toBeVisible();
  await expect(page.getByLabel("Institution", { exact: true })).not.toBeVisible();
  // Bank: Institution is prominent, in the main row.
  await page.locator(".acct", { hasText: "Everyday" }).getByRole("button", { name: "Edit" }).click();
  await expect(page.getByLabel("Institution", { exact: true })).toBeVisible();
});

test("clicking an account jumps to its filtered transactions", async ({ page }) => {
  await goto(page, "/settings/accounts");
  await page
    .locator(".acct", { hasText: "Everyday" })
    .getByRole("button", { name: "View transactions for Everyday" })
    .click();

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

test("Edit and Delete on an account row don't trigger the transactions jump", async ({ page }) => {
  await goto(page, "/settings/accounts");
  await page.locator(".acct", { hasText: "Everyday" }).getByRole("button", { name: "Edit" }).click();
  await expect(page).toHaveURL(/#\/settings\/accounts$/);
  await page.locator(".acct", { hasText: "Everyday" }).getByRole("button", { name: "Close" }).click();

  await page.locator(".acct", { hasText: "Everyday" }).getByRole("button", { name: "Delete Everyday" }).click();
  await expect(page).toHaveURL(/#\/settings\/accounts$/);
  await page.getByRole("button", { name: "Cancel" }).click();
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
  // The input is `opacity: 0` behind its track, so click the label — which is what a person
  // does anyway. Assertions still read the checkbox, since that is the state that matters.
  const toggle = row.getByRole("checkbox", { name: "Count Family Home toward net worth" });
  const label = row.locator("label.switch");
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

test("every account row keeps one shape on a small phone", async ({ page }) => {
  // The row used to be a wrapping flex line, so whether the balance sat beside the name or
  // dropped below it depended on how long the name was; a long name was cut to a few letters,
  // a two-word badge broke across two lines, and the net-worth switch landed on the badges.
  await page.setViewportSize({ width: 320, height: 874 });
  await goto(page, "/settings/accounts");
  const rows = await page.locator(".acct").evaluateAll((els) =>
    els.map((row) => {
      const box = (sel: string) => row.querySelector(sel)!.getBoundingClientRect();
      const name = row.querySelector(".name")!;
      const figures = box(".figures");
      const tags = box(".tags");
      const sw = box(".switch .track");
      return {
        name: name.textContent!.trim(),
        nameCut: name.scrollWidth > name.clientWidth,
        // The balance shares the name's line, at the right.
        balanceBesideName: Math.abs(figures.top - box(".name").top) < 6,
        wrappedBadges: [...row.querySelectorAll(".tags .badge")]
          .filter((b) => b.getBoundingClientRect().height > 30)
          .map((b) => b.textContent!.trim()),
        switchOnTags: !(sw.top >= tags.bottom || sw.bottom <= tags.top),
        // Drawn elements, not scrollWidth: on a touch screen a small button's invisible 44px
        // hit area (`.btn-sm::after`) deliberately reaches a couple of pixels past it.
        overflows: [...row.querySelectorAll("*")].some((el) => {
          const b = el.getBoundingClientRect();
          return b.width > 0 && b.right > row.getBoundingClientRect().right + 0.5;
        }),
      };
    }),
  );
  expect(rows.length).toBeGreaterThan(5);
  for (const r of rows) {
    expect(r, r.name).toMatchObject({
      nameCut: false,
      balanceBesideName: true,
      wrappedBadges: [],
      switchOnTags: false,
      overflows: false,
    });
  }
});
