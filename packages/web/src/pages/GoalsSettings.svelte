<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api, type Schemas } from "../lib/api";
  import { balances, ensureLoaded as ensureBalances } from "../lib/balances.svelte";
  import DeleteSheet from "../lib/DeleteSheet.svelte";
  import ListRow from "../lib/ListRow.svelte";
  import {
    addMonths,
    dollars,
    duration,
    isoMonthStart,
    monthLabel,
    monthOf,
    monthsBetween,
    monthsToReach,
    neededPerMonth,
    signedDollars,
  } from "../lib/goals";

  type Goal = Schemas["Goal"];
  type Solve = "date" | "monthly";
  type Form = {
    id: number | null;
    name: string;
    /** Whole dollars. */
    target: number;
    /** `YYYY-MM`. */
    month: string;
    /** Percent a year. */
    returnPct: number;
    accountIds: number[];
    /** Whole dollars a month, the "solve for date" input. */
    monthly: number;
    sortOrder: number;
  };

  let goals = $state<Goal[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let form = $state<Form | null>(null);
  let solve = $state<Solve>("monthly");
  let saving = $state(false);
  let confirmDelete = $state<Goal | null>(null);
  let delError = $state<string | null>(null);
  let delBusy = $state(false);

  const today = new Date();
  const thisMonth = addMonths(today, 0);
  const ym = (d: Date) => isoMonthStart(d).slice(0, 7);

  async function load() {
    loading = true;
    const { data, error: e } = await api.GET("/api/goals", {});
    goals = data ?? [];
    error = e ? "Failed to load goals." : null;
    loading = false;
  }
  onMount(() => {
    ensureBalances();
    load();
  });

  const accounts = $derived(balances.data?.accounts ?? []);
  const nameOf = (id: number) => accounts.find((a) => a.account_id === id)?.name;

  function startNew() {
    const ids = accounts
      .filter((a) => (a.class === "cash" || a.class === "investment") && !a.excluded_from_net_worth)
      .map((a) => a.account_id);
    form = {
      id: null,
      name: "",
      target: 1_000_000,
      month: ym(addMonths(thisMonth, 120)),
      returnPct: 5,
      accountIds: ids,
      monthly: 5_000,
      sortOrder: goals.length,
    };
    solve = "monthly";
    error = null;
    preview = null;
  }

  function startEdit(g: Goal) {
    form = {
      id: g.id,
      name: g.name,
      target: Math.round(g.target_minor / 100),
      month: g.target_date.slice(0, 7),
      returnPct: g.return_bps / 100,
      accountIds: [...g.account_ids],
      monthly: 5_000,
      sortOrder: g.sort_order,
    };
    solve = "monthly";
    error = null;
    preview = null;
  }

  // ---- live figures --------------------------------------------------------
  // What the chosen accounts hold and what the household has been leaving over, from the
  // server — which values every account in the base currency the same way the Goals page will.
  let preview = $state<Schemas["GoalProgress"] | null>(null);
  let previewSeq = 0;
  let previewTimer: ReturnType<typeof setTimeout> | undefined;
  const previewKey = $derived(form ? form.accountIds.slice().sort((a, b) => a - b).join(",") : "");

  $effect(() => {
    const key = previewKey;
    clearTimeout(previewTimer);
    if (!key) {
      preview = null;
      return;
    }
    previewTimer = setTimeout(() => untrack(() => fetchPreview()), 250);
  });

  async function fetchPreview() {
    if (!form || form.accountIds.length === 0) return;
    const mine = ++previewSeq;
    const { data } = await api.POST("/api/goals/preview", {
      params: { query: { months: 6 } },
      body: draftBody(form, form.month),
    });
    if (mine !== previewSeq || !data) return;
    const first = preview === null;
    preview = data;
    // Start the "saved each month" slider at what the household actually leaves over.
    if (first && form && data.average_left_over_minor != null) {
      form.monthly = Math.max(0, Math.round(data.average_left_over_minor / 100 / 50) * 50);
    }
  }

  function draftBody(f: Form, month: string): Schemas["SaveGoal"] {
    return {
      name: f.name.trim() || "Draft",
      target_minor: Math.round(f.target * 100),
      target_date: `${month}-01`,
      return_bps: Math.round(f.returnPct * 100),
      account_ids: f.accountIds,
      sort_order: f.sortOrder,
    };
  }

  const saved = $derived(preview?.saved_minor ?? 0);
  // What this month opened with — the balance the Goals page works this month out from, so the
  // two pages give the same figure for the same goal.
  const opening = $derived(preview?.months.at(-1)?.opening_balance_minor ?? saved);
  const pace = $derived(preview?.average_left_over_minor ?? null);
  const bps = $derived(form ? Math.round(form.returnPct * 100) : 0);
  const targetMinor = $derived(form ? Math.round(form.target * 100) : 0);
  const monthsLeft = $derived(form ? monthsBetween(thisMonth, monthOf(form.month)) : 0);
  const needed = $derived(form ? neededPerMonth(opening, targetMinor, monthsLeft, bps) : 0);
  const reachIn = $derived(form ? monthsToReach(opening, targetMinor, form.monthly * 100, bps) : null);
  const reachDate = $derived(reachIn === null ? null : addMonths(thisMonth, reachIn));

  // ---- the savings-vs-date curve -------------------------------------------------
  let width = $state(600);
  const H = 170;
  const PAD = { l: 44, r: 12, t: 12, b: 26 };
  const curve = $derived.by(() => {
    if (!form) return null;
    const anchor = Math.max(needed, pace ?? 0, form.monthly * 100, 100_00);
    const maxPmt = anchor * 2.2;
    const pts: { pmt: number; n: number }[] = [];
    for (let k = 1; k <= 60; k++) {
      const pmt = (maxPmt * k) / 60;
      const n = monthsToReach(opening, targetMinor, pmt, bps);
      if (n !== null) pts.push({ pmt, n });
    }
    if (pts.length < 2) return null;
    const maxN = Math.min(Math.max(...pts.map((p) => p.n), monthsLeft + 12), 600);
    const innerW = Math.max(10, width - PAD.l - PAD.r);
    const x = (pmt: number) => PAD.l + (pmt / maxPmt) * innerW;
    // Sooner is higher: the top of the chart is today.
    const y = (n: number) => PAD.t + (Math.min(n, maxN) / maxN) * (H - PAD.t - PAD.b);
    const path = "M" + pts.map((p) => `${x(p.pmt).toFixed(1)},${y(p.n).toFixed(1)}`).join("L");
    // Round calendar years, placed at the January each one starts.
    const yearStep = maxN > 240 ? 10 : maxN > 96 ? 5 : maxN > 36 ? 2 : 1;
    const years: { label: number; n: number }[] = [];
    const y0 = thisMonth.getFullYear();
    for (let yr = Math.ceil((y0 + 1) / yearStep) * yearStep; ; yr += yearStep) {
      const n = monthsBetween(thisMonth, new Date(yr, 0, 1));
      if (n > maxN) break;
      years.push({ label: yr, n });
    }
    const xTicks = [0.25, 0.5, 0.75, 1].map((f) => maxPmt * f);
    return { path, x, y, years, xTicks };
  });

  function shortMoney(minor: number): string {
    const v = minor / 100;
    return v >= 1000 ? `$${(v / 1000).toFixed(v >= 10_000 ? 0 : 1)}k` : `$${v.toFixed(0)}`;
  }

  // ---- save / delete -------------------------------------------------------
  const canSave = $derived(
    !!form &&
      form.name.trim().length > 0 &&
      form.target > 0 &&
      form.accountIds.length > 0 &&
      !(solve === "date" && reachDate === null),
  );

  async function save() {
    if (!form || !canSave) return;
    saving = true;
    error = null;
    const month = solve === "date" && reachDate ? ym(reachDate) : form.month;
    const body = { ...draftBody(form, month), name: form.name.trim() };
    const res =
      form.id === null
        ? await api.POST("/api/goals", { body })
        : await api.PUT("/api/goals/{id}", { params: { path: { id: form.id } }, body });
    saving = false;
    if (res.error) {
      error = (res.error as { error?: { message?: string } }).error?.message ?? "Failed to save the goal.";
      return;
    }
    form = null;
    preview = null;
    load();
  }

  async function del(g: Goal) {
    delBusy = true;
    delError = null;
    const { error: e } = await api.DELETE("/api/goals/{id}", { params: { path: { id: g.id } } });
    delBusy = false;
    if (e) {
      delError = "Couldn't delete this goal.";
      return;
    }
    confirmDelete = null;
    form = null;
    load();
  }

  function toggleAccount(id: number, on: boolean) {
    if (!form) return;
    form.accountIds = on ? [...form.accountIds, id] : form.accountIds.filter((a) => a !== id);
  }

  const CLASS_LABEL: Record<Schemas["AccountClass"], string> = {
    cash: "Cash",
    investment: "Investments",
    asset: "Assets",
    liability: "Liabilities",
  };
  const CLASS_ORDER: Schemas["AccountClass"][] = ["cash", "investment", "asset", "liability"];
  const grouped = $derived(
    CLASS_ORDER.map((c) => ({ c, rows: accounts.filter((a) => a.class === c) })).filter((g) => g.rows.length),
  );

  function subtitle(g: Goal): string {
    const n = g.account_ids.length;
    return `${dollars(g.target_minor)} by ${monthLabel(monthOf(g.target_date))} · ${n} account${n === 1 ? "" : "s"} · ${g.return_bps / 100}% return`;
  }
</script>

{#if !form}
  <div class="row spread wrap" style="margin-bottom:14px;gap:10px">
    <div>
      <h1 style="font-size:20px">Goals</h1>
      <div class="muted small">What you're saving toward, by when, and which accounts count.</div>
    </div>
    <button class="btn btn-primary btn-sm" onclick={startNew} disabled={!balances.data}>+ New goal</button>
  </div>

  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  {#if loading}
    <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
  {:else}
    <section class="card">
      <h2>Goals · {goals.length}</h2>
      {#if goals.length === 0}
        <div class="empty">No goals yet. Add one to see what has to be left over each month to reach it.</div>
      {:else}
        <div class="list-group">
          {#each goals as g (g.id)}
            <ListRow title={g.name} subtitle={subtitle(g)} onclick={() => startEdit(g)} />
          {/each}
        </div>
      {/if}
    </section>
  {/if}
{:else}
  <div class="row spread wrap" style="margin-bottom:14px;gap:10px">
    <h1 style="font-size:20px">{form.id === null ? "New goal" : "Edit goal"}</h1>
    <div class="row" style="gap:8px">
      <button class="btn btn-sm" onclick={() => ((form = null), (preview = null), (error = null))}>Cancel</button>
      <button class="btn btn-primary btn-sm" onclick={save} disabled={!canSave || saving}>Save goal</button>
    </div>
  </div>
  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}

  <div class="grid">
    <section class="card">
      <div class="card-title">
        <h2>What it takes</h2>
        <div class="seg" role="radiogroup" aria-label="Work out">
          <button type="button" role="radio" aria-checked={solve === "monthly"} class={{ on: solve === "monthly" }} onclick={() => (solve = "monthly")}
            >Monthly amount</button
          >
          <button type="button" role="radio" aria-checked={solve === "date"} class={{ on: solve === "date" }} onclick={() => (solve = "date")}
            >Date reached</button
          >
        </div>
      </div>
      <div class="levers">
        <div class="sliders">
          <div class="lever name">
            <label for="g-name">Name</label>
            <input id="g-name" class="input" bind:value={form.name} placeholder="e.g. $2M by 40" maxlength="100" />
          </div>
          <div class="lever">
            <label for="g-target">Target</label>
            <input id="g-target-range" type="range" min="10000" max="5000000" step="10000" bind:value={form.target} aria-label="Target amount" />
            <input id="g-target" class="input num" type="number" min="1" step="1000" bind:value={form.target} />
          </div>
          <div class="lever">
            <label for="g-date">Target date</label>
            <input
              type="range"
              min="1"
              max="480"
              step="1"
              aria-label="Months until the target date"
              disabled={solve === "date"}
              value={monthsLeft}
              oninput={(e) => form && (form.month = ym(addMonths(thisMonth, Number(e.currentTarget.value))))}
            />
            <input id="g-date" class="input num" type="month" bind:value={form.month} disabled={solve === "date"} min={ym(addMonths(thisMonth, 1))} />
          </div>
          <div class="lever">
            <label for="g-return">Expected return</label>
            <input type="range" min="0" max="10" step="0.25" bind:value={form.returnPct} aria-label="Expected return, percent a year" />
            <span class="row num-wrap"><input id="g-return" class="input num" type="number" min="0" max="25" step="0.25" bind:value={form.returnPct} /><span class="faint">%</span></span>
          </div>
          <div class="lever">
            <label for="g-monthly">Saved each month</label>
            <input
              type="range"
              min="0"
              max={Math.max(20000, Math.ceil((form.monthly * 2) / 1000) * 1000)}
              step="50"
              bind:value={form.monthly}
              disabled={solve === "monthly"}
              aria-label="Saved each month"
            />
            <input id="g-monthly" class="input num" type="number" min="0" step="50" bind:value={form.monthly} disabled={solve === "monthly"} />
          </div>
        </div>

        <div class="answer" aria-live="polite">
          {#if !preview}
            <span class="spinner"></span>
          {:else if solve === "monthly"}
            <div class="label">Needed each month</div>
            <div class="big tabular">{dollars(needed)}</div>
            <div class="small muted">
              for {duration(Math.max(0, monthsLeft))}, from {dollars(opening)} saved at the start of
              {thisMonth.toLocaleDateString("en-NZ", { month: "long" })}
            </div>
            {#if pace !== null}
              <div class={["small", { pos: pace >= needed, neg: pace < needed }]}>
                {signedDollars(pace - needed)} a month vs your 6-month average of {dollars(pace)}
              </div>
            {/if}
          {:else if reachDate}
            <div class="label">You reach {dollars(targetMinor)} in</div>
            <div class="big">{monthLabel(reachDate)}</div>
            <div class="small muted">{reachIn === 0 ? "already there" : `${duration(reachIn ?? 0)} from the start of this month`}</div>
          {:else}
            <div class="label">At {dollars(form.monthly * 100)} a month</div>
            <div class="big">Not reached</div>
            <div class="small muted">within a century — save more, or assume more growth</div>
          {/if}
        </div>
      </div>
    </section>

    <section class="card">
      <div class="card-title">
        <h2>Monthly saving vs date reached</h2>
        <span class="small faint">at {form.returnPct}% a year</span>
      </div>
      <div class="chart" bind:clientWidth={width}>
        {#if curve}
          <svg {width} height={H} role="img" aria-label="How much sooner the goal is reached as the monthly saving rises">
            {#each curve.years as yr}
              <line x1={PAD.l} x2={width - PAD.r} y1={curve.y(yr.n)} y2={curve.y(yr.n)} class="grid-line" />
              <text x={PAD.l - 8} y={curve.y(yr.n) + 4} text-anchor="end" class="axis">{yr.label}</text>
            {/each}
            {#each curve.xTicks as t}
              <text x={curve.x(t)} y={H - 6} text-anchor="end" class="axis">{shortMoney(t)}/mo</text>
            {/each}
            {#if solve === "monthly" && monthsLeft > 0}
              <line x1={PAD.l} x2={width - PAD.r} y1={curve.y(monthsLeft)} y2={curve.y(monthsLeft)} class="target-line" />
              <text x={width - PAD.r} y={curve.y(monthsLeft) - 6} text-anchor="end" class="axis">{monthLabel(monthOf(form.month))}</text>
            {/if}
            <path d={curve.path} class="curve" />
            {#if pace !== null && pace > 0}
              {const n = $derived(monthsToReach(opening, targetMinor, pace, bps))}
              {#if n !== null}
                <circle cx={curve.x(pace)} cy={curve.y(n)} r="5" class="pace-dot" />
              {/if}
            {/if}
            {#if solve === "date" && reachIn !== null}
              <circle cx={curve.x(form.monthly * 100)} cy={curve.y(reachIn)} r="5" class="you-dot" />
            {/if}
          </svg>
        {/if}
      </div>
      <p class="small faint" style="margin-top:4px">
        Higher is sooner. The line is when each monthly saving reaches the target{#if pace !== null}; the
          amber dot is your 6-month average{/if}.
      </p>
    </section>

    <section class="card">
      <div class="card-title">
        <h2>Counts toward the goal</h2>
        {#if preview}<span class="small muted">{dollars(saved)} today</span>{/if}
      </div>
      {#each grouped as g (g.c)}
        <div class="group-label">{CLASS_LABEL[g.c]}</div>
        <div class="accts">
        {#each g.rows as a (a.account_id)}
          <label class="acct">
            <input
              type="checkbox"
              checked={form.accountIds.includes(a.account_id)}
              onchange={(e) => toggleAccount(a.account_id, e.currentTarget.checked)}
            />
            <span>{a.name}</span>
          </label>
        {/each}
        </div>
      {/each}
      {#if form.accountIds.length === 0}<div class="small neg" style="margin-top:8px">Choose at least one account.</div>{/if}
      {#each form.accountIds.filter((id) => !nameOf(id)) as id}
        <div class="small faint">An archived account (#{id}) also counts.</div>
      {/each}
    </section>

    {#if form.id !== null}
      {const id = $derived(form.id)}
      <ul class="menu-list">
        <li>
          <button type="button" class="danger" onclick={() => (confirmDelete = goals.find((g) => g.id === id) ?? null)}>Delete goal</button>
        </li>
      </ul>
    {/if}
  </div>
{/if}

<DeleteSheet
  noun="goal"
  name={confirmDelete?.name ?? null}
  note="Only the goal goes. Its accounts and their history are untouched."
  error={delError}
  busy={delBusy}
  onconfirm={() => confirmDelete && del(confirmDelete)}
  onclose={() => ((confirmDelete = null), (delError = null))}
/>

<style>
  .card-title {
    margin-bottom: 10px;
  }
  /* The title row spaces itself; app.css's .card h2 margin would double it. */
  .card-title h2 {
    margin-bottom: 0;
  }
  .seg {
    display: inline-flex;
    border: 1px solid var(--border-strong);
    border-radius: var(--r);
    overflow: hidden;
  }
  .seg button {
    border: 0;
    background: transparent;
    color: var(--text-muted);
    padding: 6px 12px;
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .seg button.on {
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .levers {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
    gap: 16px;
    align-items: center;
  }
  @container main (max-width: 640px) {
    .levers {
      grid-template-columns: 1fr;
    }
  }
  .lever {
    display: grid;
    grid-template-columns: 116px minmax(0, 1fr) 140px;
    gap: 10px;
    align-items: center;
    padding: 5px 0;
    border-bottom: 1px solid var(--border);
  }
  .lever:last-child {
    border-bottom: 0;
  }
  .lever.name input {
    grid-column: 2 / -1;
  }
  @container main (max-width: 520px) {
    .lever {
      grid-template-columns: minmax(0, 1fr) 140px;
    }
    .lever {
      row-gap: 4px;
    }
    .lever label {
      grid-column: 1 / -1;
    }
    .lever.name input {
      grid-column: 1 / -1;
    }
  }
  .lever label {
    font-size: 13px;
    color: var(--text-muted);
  }
  .lever input[type="range"] {
    width: 100%;
    accent-color: var(--accent);
  }
  .lever input:disabled {
    opacity: 0.45;
  }
  .num {
    padding: 5px 10px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .num-wrap {
    gap: 6px;
  }
  .answer {
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }
  .answer .label {
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
  }
  .big {
    font-size: 28px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .tabular {
    font-variant-numeric: tabular-nums;
  }
  .chart {
    width: 100%;
    overflow: hidden;
  }
  .chart svg {
    display: block;
  }
  .grid-line {
    stroke: var(--border);
  }
  .axis {
    font-size: 11px;
    fill: var(--text-faint);
  }
  .curve {
    fill: none;
    stroke: var(--text);
    stroke-width: 2.5;
  }
  .target-line {
    stroke: var(--text-faint);
    stroke-dasharray: 4 4;
  }
  .pace-dot {
    fill: var(--warn);
  }
  .you-dot {
    fill: var(--surface);
    stroke: var(--text);
    stroke-width: 2.5;
  }
  .group-label {
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
    margin: 10px 0 2px;
  }
  .group-label:first-of-type {
    margin-top: 0;
  }
  .accts {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    column-gap: 16px;
  }
  .acct {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 5px 0;
    border-bottom: 1px solid var(--border);
    font-size: 14px;
    cursor: pointer;
  }
  .acct span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .acct input {
    accent-color: var(--accent);
  }
</style>
