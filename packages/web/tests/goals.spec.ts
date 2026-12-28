import { test, expect } from "./fixtures";

/**
 * A goal is made in Settings › Goals and tracked on the Goals page. The figures themselves are
 * pinned by the backend suite (`packages/api-tests/specs/goals.spec.ts`); these pin that a
 * person can get from one to the other, and that the pages draw what the API sends.
 *
 * The backend is shared by the whole run, so the goal made here is deleted at the end — and the
 * two run in order, because the empty state is only empty until the second one saves a goal.
 */
test.describe.configure({ mode: "serial" });

test("with no goals, the Goals page points to where one is made", async ({ page }) => {
  await page.goto("/#/goals");
  await expect(page.getByRole("heading", { name: "No goals yet" })).toBeVisible();
  await page.getByRole("link", { name: "Add a goal" }).click();
  await expect(page).toHaveURL(/#\/settings\/goals$/);
});

test("a goal made in settings is tracked on the Goals page", async ({ page }) => {
  await page.goto("/#/settings/goals");
  await page.getByRole("button", { name: "+ New goal" }).click();
  await page.getByLabel("Name").fill("Test goal");

  // The live answer arrives once the server has valued the ticked accounts.
  const answer = page.locator(".answer");
  await expect(answer).toContainText("Needed each month");
  await expect(answer).toContainText("$");

  // Asking the other question swaps the answer for a date.
  await page.getByRole("radio", { name: "Date reached" }).click();
  await expect(answer).toContainText(/You reach|Not reached/);
  await page.getByRole("radio", { name: "Monthly amount" }).click();

  await page.getByRole("button", { name: "Save goal" }).click();
  await expect(page.getByRole("button", { name: /^Test goal/ })).toBeVisible();

  await page.locator('.rail a[href="#/goals"]').click();
  await expect(page).toHaveURL(/#\/goals$/);
  await expect(page.getByRole("heading", { name: /so far$/ })).toBeVisible();
  await expect(page.locator(".stat .label").getByText("Needed", { exact: true })).toBeVisible();
  await expect(page.getByRole("img", { name: /left over each month/ })).toBeVisible();

  const goals: { id: number; name: string }[] = await (await page.request.get("/api/goals")).json();
  for (const g of goals.filter((g) => g.name === "Test goal")) {
    await page.request.delete(`/api/goals/${g.id}`);
  }
});
