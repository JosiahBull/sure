<script lang="ts">
  import { onMount } from "svelte";
  import { api, formatDate, formatMoney, type Schemas } from "../lib/api";
  import DeleteSheet from "../lib/DeleteSheet.svelte";
  import ListRow from "../lib/ListRow.svelte";
  import Sheet from "../lib/Sheet.svelte";

  type CronKind = Schemas["CronKind"];
  type Cron = Schemas["Cron"];

  let accounts = $state<Schemas["Account"][]>([]);
  let crons = $state<Cron[]>([]);
  let error = $state<string | null>(null);
  let loading = $state(true);

  let showAdd = $state(false);
  let detail = $state<number | null>(null);
  let confirmDelete = $state<number | null>(null);
  let delBusy = $state(false);
  let running = $state(false);
  let openSwipe = $state<number | null>(null);

  const KINDS: CronKind[] = ["appreciation", "depreciation", "interest", "fixed_transaction"];
  function kindLabel(k: CronKind): string {
    switch (k) {
      case "appreciation":
        return "Appreciation";
      case "depreciation":
        return "Depreciation";
      case "interest":
        return "Interest";
      case "fixed_transaction":
        return "Fixed transaction";
    }
  }

  const blank = () => ({
    name: "",
    account_id: accounts[0]?.id ?? 0,
    kind: "appreciation" as CronKind,
    rate: "1",
    amount: "",
    start_date: new Date().toISOString().slice(0, 10),
  });
  let cf = $state(blank());

  const accountName = $derived(new Map(accounts.map((a) => [a.id, a.name])));
  const currencyOf = $derived(new Map(accounts.map((a) => [a.id, a.currency_code])));
  const detailCron = $derived(detail === null ? null : (crons.find((c) => c.id === detail) ?? null));
  const deletingCron = $derived(
    confirmDelete === null ? null : (crons.find((c) => c.id === confirmDelete) ?? null),
  );

  async function load() {
    const [a, cr] = await Promise.all([api.GET("/api/accounts", {}), api.GET("/api/crons", {})]);
    accounts = a.data ?? [];
    crons = cr.data ?? [];
    loading = false;
  }
  onMount(load);

  /** How much, per what: "+1%/yr", "-$15.99/mo". */
  function rateOf(c: Cron): string {
    if (c.kind === "fixed_transaction") {
      return `${formatMoney(c.amount_minor ?? 0, currencyOf.get(c.account_id) ?? "NZD")}/mo`;
    }
    const pct = (c.rate_bps ?? 0) / 100;
    const sign = c.kind === "depreciation" ? "−" : "+";
    return `${sign}${pct.toLocaleString(undefined, { maximumFractionDigits: 2 })}%/yr`;
  }
  const lastRun = (c: Cron) => (c.last_run_on ? `last run ${formatDate(c.last_run_on)}` : "not run yet");

  function openAdd() {
    cf = blank();
    error = null;
    showAdd = true;
  }
  async function addCron() {
    if (!cf.name.trim() || !cf.account_id) return;
    const fixed = cf.kind === "fixed_transaction";
    const body: Schemas["SaveCron"] = {
      name: cf.name,
      account_id: cf.account_id,
      kind: cf.kind,
      start_date: cf.start_date,
      enabled: true,
      rate_bps: fixed ? null : Math.round(parseFloat(cf.rate || "0") * 100),
      amount_minor: fixed ? Math.round(parseFloat(cf.amount || "0") * 100) : null,
    };
    const { error: e } = await api.POST("/api/crons", { body });
    if (e) {
      error = "Failed to add scheduled adjustment.";
      return;
    }
    showAdd = false;
    load();
  }
  async function runCron(id: number) {
    openSwipe = null;
    running = true;
    await api.POST("/api/crons/{id}/run", { params: { path: { id } } });
    running = false;
    load();
  }
  function askDelete(id: number) {
    openSwipe = null;
    detail = null;
    confirmDelete = id;
  }
  async function delCron(id: number) {
    delBusy = true;
    await api.DELETE("/api/crons/{id}", { params: { path: { id } } });
    delBusy = false;
    confirmDelete = null;
    load();
  }
</script>

<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <div>
    <h1 style="font-size:20px">Scheduled adjustments</h1>
    <div class="muted small">
      A house that appreciates 1%/yr, or a recurring subscription. Applied monthly and recorded so
      each period can be undone.
    </div>
  </div>
  <button class="btn btn-primary btn-sm" onclick={openAdd}>+ New adjustment</button>
</div>

{#if loading}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{:else}
  <section class="card">
    <h2>Adjustments · {crons.length}</h2>
    {#if crons.length === 0}
      <div class="empty">None yet.</div>
    {:else}
      <div class="list-group">
        {#each crons as c (c.id)}
          <ListRow
            title={c.name}
            value={rateOf(c)}
            negative={c.kind === "depreciation" || (c.kind === "fixed_transaction" && (c.amount_minor ?? 0) < 0)}
            subtitle="{kindLabel(c.kind)} · {accountName.get(c.account_id) ?? '—'} · {lastRun(c)}"
            muted={!c.enabled}
            onclick={() => ((openSwipe = null), (detail = c.id))}
            swipeOpen={openSwipe === c.id}
            onswipeopen={() => (openSwipe = c.id)}
            onswipeclose={() => {
              if (openSwipe === c.id) openSwipe = null;
            }}
            onswipefull={() => askDelete(c.id)}
          >
            {#snippet actions()}
              <button type="button" class="sw-edit" onclick={() => runCron(c.id)}>Run</button>
              <button type="button" class="sw-del" onclick={() => askDelete(c.id)}>Delete</button>
            {/snippet}
          </ListRow>
        {/each}
      </div>
    {/if}
  </section>
{/if}

<Sheet open={detailCron !== null} title={detailCron?.name ?? ""} onclose={() => (detail = null)}>
  {#if detailCron}
    {const c = $derived(detailCron)}
    <div class="sheet-summary">
      <div class={["big tabular", { neg: c.kind === "depreciation" }]}>{rateOf(c)}</div>
      <div class="small muted">{kindLabel(c.kind)} · {accountName.get(c.account_id) ?? "—"}</div>
      <div class="small faint">Since {formatDate(c.start_date)} · {lastRun(c)}</div>
    </div>
    <ul class="menu-list">
      <li>
        <button type="button" disabled={running} onclick={() => runCron(c.id)}>
          {running ? "Running…" : "Run now"}
        </button>
      </li>
    </ul>
    <p class="menu-note">Applies every month that has come due up to today.</p>
    <ul class="menu-list">
      <li><button type="button" class="danger" onclick={() => askDelete(c.id)}>Delete adjustment</button></li>
    </ul>
  {/if}
</Sheet>

<Sheet open={showAdd} title="New adjustment" closeLabel="Cancel" onclose={() => (showAdd = false)}>
  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  <div class="grid" style="grid-template-columns:1fr;gap:12px">
    <label class="field">Name
      <input class="input" placeholder="e.g. Home appreciation" bind:value={cf.name} />
    </label>
    <label class="field">Account
      <select class="select" bind:value={cf.account_id}>
        {#each accounts as a}<option value={a.id}>{a.name}</option>{/each}
      </select>
    </label>
    <label class="field">Kind
      <select class="select" bind:value={cf.kind}>
        {#each KINDS as k}<option value={k}>{kindLabel(k)}</option>{/each}
      </select>
    </label>
    {#if cf.kind === "fixed_transaction"}
      <label class="field">Amount each month (negative for spending)
        <input class="input tabular" inputmode="decimal" placeholder="-15.99" bind:value={cf.amount} />
      </label>
    {:else}
      <label class="field">Rate, % per year
        <input class="input tabular" inputmode="decimal" placeholder="1" bind:value={cf.rate} />
      </label>
    {/if}
    <label class="field">Starting
      <input class="input" type="date" bind:value={cf.start_date} />
    </label>
  </div>
  {#snippet footer()}
    <button
      type="button"
      class="btn btn-primary btn-block"
      onclick={addCron}
      disabled={!cf.name.trim() || !cf.account_id}>Add adjustment</button
    >
  {/snippet}
</Sheet>

<DeleteSheet
  noun="adjustment"
  name={deletingCron?.name ?? null}
  note="Values and transactions it has already recorded stay where they are."
  busy={delBusy}
  onconfirm={() => confirmDelete !== null && delCron(confirmDelete)}
  onclose={() => (confirmDelete = null)}
/>
