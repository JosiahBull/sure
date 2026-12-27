import { test, expect } from "../fixtures";
import type { SureClient } from "../../client/src/index";
import { createAccount, createCategory, createTransaction } from "../helpers";

/**
 * A savings goal measures two things: what the accounts it counts hold, and what the household
 * leaves over each month. These pin both against a small ledger whose figures can be worked out
 * by hand, and pin that each month's "needed" is worked out from the balance that month opened
 * with.
 *
 * The server's clock is real, so the ledger is laid out relative to the current month (in UTC,
 * which is the server's "today").
 */

const now = new Date();
/** The first of the month `offset` months from the current one, as `YYYY-MM-DD`. */
function monthStart(offset: number, day = 1): string {
  const d = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + offset, day));
  return d.toISOString().slice(0, 10);
}
const ym = (offset: number) => monthStart(offset).slice(0, 7);

async function household(api: SureClient) {
  const salary = (await createCategory(api, "Salary", "income")).id;
  const groceries = (await createCategory(api, "Groceries")).id;
  const savings = await createAccount(api, "Savings", "savings", "NZD", {
    opening_balance_minor: 10_000_00,
    opening_balance_date: monthStart(-6),
  });
  const everyday = await createAccount(api, "Everyday", "bank", "NZD", {
    opening_balance_minor: 0,
    opening_balance_date: monthStart(-6),
  });
  // Two complete months: $3,000 in and $1,000 out, then $3,000 in and $2,500 out.
  for (const [offset, spent] of [
    [-2, 1_000_00],
    [-1, 2_500_00],
  ] as const) {
    await createTransaction(api, { account_id: everyday.id, posted_at: monthStart(offset, 1), amount_minor: 3_000_00, category_id: salary });
    await createTransaction(api, { account_id: everyday.id, posted_at: monthStart(offset, 9), amount_minor: -spent, category_id: groceries });
  }
  // Saving lands in the counted account mid-month. Kept out of cashflow, so it moves the saved
  // balance without also counting as cash in.
  await createTransaction(api, {
    account_id: savings.id,
    posted_at: monthStart(-1, 15),
    amount_minor: 1_000_00,
    exclude_from_cashflow: true,
  });
  return { savings, everyday };
}

const goalBody = (account_ids: number[], overrides: Record<string, unknown> = {}) => ({
  name: "House deposit",
  target_minor: 20_000_00,
  target_date: monthStart(6),
  return_bps: 0,
  account_ids,
  ...overrides,
});

test("a goal is created, listed, changed and deleted with its accounts", async ({ api }) => {
  const { savings, everyday } = await household(api);

  const created = await api.POST("/api/goals", { body: goalBody([savings.id, everyday.id]) });
  expect(created.response.status).toBe(201);
  const goal = created.data!;
  expect(goal.account_ids).toEqual([savings.id, everyday.id].sort((a, b) => a - b));

  const updated = await api.PUT("/api/goals/{id}", {
    params: { path: { id: goal.id } },
    body: goalBody([savings.id], { name: "Deposit", return_bps: 450 }),
  });
  expect(updated.response.status).toBe(200);
  expect(updated.data).toMatchObject({ name: "Deposit", return_bps: 450, account_ids: [savings.id] });

  const listed = await api.GET("/api/goals", {});
  expect(listed.data).toEqual([updated.data]);

  const deleted = await api.DELETE("/api/goals/{id}", { params: { path: { id: goal.id } } });
  expect(deleted.response.status).toBe(204);
  const gone = await api.GET("/api/goals/{id}", { params: { path: { id: goal.id } } });
  expect(gone.response.status).toBe(404);
});

test("an unusable goal is refused with a reason", async ({ api }) => {
  const { savings } = await household(api);
  const cases: [Record<string, unknown>, RegExp][] = [
    [goalBody([]), /at least one account/],
    [goalBody([savings.id], { name: "  " }), /name is required/],
    [goalBody([savings.id], { target_minor: 0 }), /more than zero/],
    [goalBody([savings.id], { return_bps: 3_000 }), /return_bps/],
    [goalBody([savings.id + 1_000]), /does not exist/],
    [goalBody([savings.id], { target_date: "2037-02-30" }), /no such day/],
  ];
  for (const [body, message] of cases) {
    const { response, error } = await api.POST("/api/goals", { body: body as never });
    expect(response.status, JSON.stringify(body)).toBe(422);
    expect((error as { error: { message: string } }).error.message).toMatch(message);
  }
  expect((await api.GET("/api/goals", {})).data).toEqual([]);
});

test("progress judges each month from the balance it opened with", async ({ api }) => {
  const { savings } = await household(api);
  const goal = (await api.POST("/api/goals", { body: goalBody([savings.id]) })).data!;

  const { data, response } = await api.GET("/api/goals/{id}/progress", {
    params: { path: { id: goal.id }, query: { months: 2 } },
  });
  expect(response.status).toBe(200);
  const p = data!;

  // Only the counted account: the everyday account's leftover cash is not "saved".
  expect(p.saved_minor).toBe(11_000_00);
  expect(p.months.map((m) => [m.month, m.opening_balance_minor, m.left_over_minor, m.needed_minor, m.complete])).toEqual([
    // $10,000 to find in eight months.
    [ym(-2), 10_000_00, 2_000_00, 1_250_00, true],
    [ym(-1), 10_000_00, 500_00, 1_428_58, true],
    // $9,000 to find in the six months left.
    [ym(0), 11_000_00, 0, 1_500_00, false],
  ]);
  expect(p.average_left_over_minor).toBe(1_250_00);
  // $9,000 at $1,250 a month is eight months from now.
  expect(p.projected_month).toBe(ym(8));
});

test("a preview values an unsaved goal exactly as the saved one", async ({ api }) => {
  const { savings } = await household(api);
  const goal = (await api.POST("/api/goals", { body: goalBody([savings.id]) })).data!;
  const saved = (await api.GET("/api/goals/{id}/progress", { params: { path: { id: goal.id }, query: { months: 2 } } })).data!;

  const preview = await api.POST("/api/goals/preview", {
    params: { query: { months: 2 } },
    body: goalBody([savings.id]),
  });
  expect(preview.response.status).toBe(200);
  expect(preview.data!.goal.id).toBe(0);
  expect(preview.data!.months).toEqual(saved.months);
  expect(preview.data!.saved_minor).toBe(saved.saved_minor);

  // Nothing was stored.
  expect((await api.GET("/api/goals", {})).data).toHaveLength(1);
});

test("deleting an account drops it from the goal", async ({ api }) => {
  const { savings } = await household(api);
  const spare = await createAccount(api, "Spare", "savings");
  const goal = (await api.POST("/api/goals", { body: goalBody([savings.id, spare.id]) })).data!;
  const del = await api.DELETE("/api/accounts/{id}", { params: { path: { id: spare.id } } });
  expect(del.response.status).toBe(204);
  const after = await api.GET("/api/goals/{id}", { params: { path: { id: goal.id } } });
  expect(after.data!.account_ids).toEqual([savings.id]);
});

test("goals survive a config export and import", async ({ api }) => {
  const { savings } = await household(api);
  const goal = (await api.POST("/api/goals", { body: goalBody([savings.id]) })).data!;

  const snapshot = await api.GET("/api/config/export", {});
  await api.DELETE("/api/goals/{id}", { params: { path: { id: goal.id } } });

  const restored = await api.POST("/api/config/import", { body: snapshot.data as never });
  expect(restored.response.status).toBe(200);
  expect((restored.data as { counts: { goals: number } }).counts.goals).toBe(1);
  expect((await api.GET("/api/goals", {})).data).toEqual([goal]);
});
