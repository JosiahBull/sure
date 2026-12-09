import { type Page } from "@playwright/test";

import { test, expect } from "./fixtures";

async function goto(page: Page, route: string) {
  await page.goto(`/#${route}`);
  await page.waitForLoadState("networkidle");
}

async function expressionOf(page: Page, name: string): Promise<string | undefined> {
  const res = await page.request.get("/api/rules");
  const rules = (await res.json()) as Array<{ name: string; expression: string }>;
  return rules.find((r) => r.name === name)?.expression;
}

const SEED_SUPERMARKETS =
  "is_expense and (contains(lower(description), 'countdown') or contains(lower(description), 'new world') or contains(lower(description), \"pak'nsave\"))";

/** Open a rule's sheet by tapping its row. */
async function openRule(page: Page, name: string) {
  await page.locator(".rule", { hasText: name }).getByRole("button").first().click();
  await expect(page.getByRole("dialog", { name })).toBeVisible();
}

/** Delete a rule the way a person does: its sheet, then the confirmation. */
async function deleteRule(page: Page, name: string) {
  await openRule(page, name);
  await page.getByRole("dialog", { name }).getByRole("button", { name: "Delete rule" }).click();
  await page.getByRole("dialog", { name: "Delete rule?" }).getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page.locator(".rule", { hasText: name })).toHaveCount(0);
}

/** The first audit-log run that changed something, opened into its sheet. */
async function openChangedRun(page: Page) {
  await page.locator(".audit .lr", { hasText: /\d+ changed/ }).first().getByRole("button").click();
  const sheet = page.getByRole("dialog").filter({ has: page.locator(".txn-change") });
  await expect(sheet.locator(".txn-change").first()).toBeVisible();
  return sheet;
}

// Editing reconstructs the visual tree from the stored Zen; the seed's three OR'd
// `contains(...)` collapse into one multi-value "Description contains …" row (keeping
// the `"pak'nsave"` value), and saving the rebuilt tree preserves the exact expression.
test("editing a rule reconstructs it and round-trips on save", async ({ page }) => {
  await goto(page, "/settings/rules");
  await openRule(page, "Supermarkets → Groceries");
  await page.getByRole("button", { name: "Edit rule" }).click();

  // Scoped: the account panel (persistent across every page) also has an "All" tab.
  await expect(
    page.getByLabel("Combine conditions").getByRole("button", { name: "All", exact: true })
  ).toBeVisible();
  await expect(page.locator(".tag", { hasText: "countdown" })).toBeVisible();
  await expect(page.locator(".tag", { hasText: "new world" })).toBeVisible();
  await expect(page.locator(".tag", { hasText: "pak'nsave" })).toBeVisible();

  await page.getByRole("button", { name: "Save changes" }).click();
  await expect(page.getByRole("dialog", { name: "Edit rule" })).toHaveCount(0);
  await expect(page.locator(".rule", { hasText: "Supermarkets → Groceries" })).toBeVisible();
  expect(await expressionOf(page, "Supermarkets → Groceries")).toBe(SEED_SUPERMARKETS);
});

// Building from scratch: pick a value, see the live match preview, save, and confirm
// the emitted Zen (checked via the API — it's intentionally not shown in the UI).
test("can build a new rule, preview matches, and save", async ({ page }) => {
  await goto(page, "/settings/rules");
  await page.getByRole("button", { name: "+ New rule" }).click();
  await page.getByPlaceholder("Groceries").fill("Coffee shops");

  const valueInput = page.getByPlaceholder("e.g. countdown");
  await valueInput.fill("countdown");
  await valueInput.press("Enter");

  await expect(page.getByText(/Matches \d+ transaction/)).toBeVisible();

  await page.getByRole("button", { name: "Create rule" }).click();
  await expect(page.locator(".rule", { hasText: "Coffee shops" })).toBeVisible();
  expect(await expressionOf(page, "Coffee shops")).toBe("contains(lower(description), 'countdown')");

  // Clean up so the shared test database isn't perturbed for other specs.
  await deleteRule(page, "Coffee shops");
});

// A rule's sheet switches it off without opening the editor, and the row says so.
test("a rule can be switched off from its sheet", async ({ page }) => {
  await goto(page, "/settings/rules");
  const name = "Supermarkets → Groceries";
  await openRule(page, name);
  const sheet = page.getByRole("dialog", { name });
  const enabled = sheet.getByRole("checkbox", { name: `Enable ${name}` });
  const row = sheet.locator("label.menu-row", { hasText: "Enabled" });
  await expect(enabled).toBeChecked();
  await row.click();
  await expect(page.locator(".rule", { hasText: name }).locator(".lr-flag")).toHaveText("Off");
  await expect(enabled).not.toBeChecked();
  await row.click();
  await expect(page.locator(".rule", { hasText: name }).locator(".lr-flag")).toHaveCount(0);
  await expect(enabled).toBeChecked();
});

// Tapping a run in the audit log opens what it changed, transaction by transaction.
test("an audit-log run opens into a per-transaction diff", async ({ page }) => {
  await goto(page, "/settings/rules");
  const sheet = await openChangedRun(page);
  await expect(sheet.locator(".txn-desc").first()).not.toBeEmpty(); // its description
  await expect(sheet.locator(".txn-diff").first()).toContainText("→"); // before → after
  await expect(sheet.getByRole("button", { name: "Undo this run" })).toBeVisible();

  await sheet.getByRole("button", { name: "Done" }).click();
  await expect(page.locator(".txn-change")).toHaveCount(0);
});

// Each run is listed under the rule it applied (not just a generic "Single rule").
test("audit log shows which rule each run applied", async ({ page }) => {
  await goto(page, "/settings/rules");
  // The seed ran the supermarkets rule, so the audit log names it.
  await expect(page.locator(".audit .list-group")).toContainText("Supermarkets → Groceries");
});

// A changed transaction links through to it on the transactions page, highlighted.
test("a changed transaction links to the transactions page", async ({ page }) => {
  await goto(page, "/settings/rules");
  const sheet = await openChangedRun(page);
  await sheet.locator(".txn-line").first().click();

  await expect(page).toHaveURL(/#\/transactions\?tx=\d+/);
  // The default (date-sorted) view groups rows by day as ".tx-row" divs, not a <table>.
  await expect(page.locator(".tx-row.highlight")).toBeVisible();
});

// Regression for the audit-log diff's layout, on a mobile viewport: the change rows were once
// given class="app", colliding with the global `.app { min-height: 100dvh }` shell rule, which
// stretched every one to the full viewport height; and the diff once sat in a table wider than
// the screen, so its amounts were off-screen.
test("audit-log diff rows stay compact and don't overflow horizontally", async ({ page }) => {
  await goto(page, "/settings/rules");
  const sheet = await openChangedRun(page);
  const firstChange = sheet.locator(".txn-change").first();

  // Each change row is two short lines — nowhere near a full viewport height.
  const height = await firstChange.evaluate((el) => el.getBoundingClientRect().height);
  expect(height).toBeLessThan(200);

  // Every amount ends inside the sheet.
  const viewport = page.viewportSize()!.width;
  const rights = await sheet
    .locator(".txn-line .tabular")
    .evaluateAll((els) => els.map((el) => el.getBoundingClientRect().right));
  for (const right of rights) expect(right).toBeLessThanOrEqual(viewport);
});

// A numeric field exercises the non-text value editor and the `abs_amount` mapping.
test("numeric field builds an amount comparison", async ({ page }) => {
  await goto(page, "/settings/rules");
  await page.getByRole("button", { name: "+ New rule" }).click();
  await page.getByPlaceholder("Groceries").fill("Big spend");

  await page.getByLabel("Field", { exact: true }).selectOption({ label: "Amount" });
  await page.getByLabel("Condition", { exact: true }).selectOption({ label: "is greater than" });
  await page.getByRole("spinbutton").fill("100");

  await page.getByRole("button", { name: "Create rule" }).click();
  await expect(page.locator(".rule", { hasText: "Big spend" })).toBeVisible();
  expect(await expressionOf(page, "Big spend")).toBe("abs_amount > 100");

  await deleteRule(page, "Big spend");
});
