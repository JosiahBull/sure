<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api, formatMoney, formatDate, type Schemas } from "../lib/api";
  import { keep, lastKnown, onMutationSettled } from "../lib/lastKnown";
  import { activeRange, filters, periodKey, periodLinkParams } from "../lib/state.svelte";
  import { navigate } from "../lib/router.svelte";
  import { Tween } from "svelte/motion";
  import { cubicOut } from "svelte/easing";
  import LineChart from "../lib/charts/LineChart.svelte";
  import Sankey, { type SankeyTarget } from "../lib/charts/Sankey.svelte";
  import FxNotice from "../lib/FxNotice.svelte";
  import LastKnownNote from "../lib/LastKnownNote.svelte";
  import StaleFeedNotice from "../lib/StaleFeedNotice.svelte";

  let nw = $state<Schemas["NetWorthSeries"] | null>(null);
  let sankey = $state<Schemas["SankeyGraph"] | null>(null);
  let flowExpanded = $state(false);
  let forciblyIncludeAll = $state(false);
  let loading = $state(true);
  let error = $state<string | null>(null);
  /** What is drawn is not yet the server's answer for this period — kept, or another period's. */
  let stale = $state(false);
  /** When the kept answer being drawn was fetched, once its refresh has failed. */
  let failedOverKept = $state<number | null>(null);
  /** Only the latest load may write: a slow answer for the old period must not land last. */
  let loadSeq = 0;

  /** Sample finer as the window narrows so a zoomed-in range stays legible. */
  function intervalFor(from?: string, to?: string): "day" | "week" | "month" {
    if (!from || !to) return "month";
    const days = (new Date(to).getTime() - new Date(from).getTime()) / 86_400_000;
    if (days <= 31) return "day";
    if (days <= 180) return "week";
    return "month";
  }

  async function load() {
    const mine = ++loadSeq;
    loading = true;
    error = null;
    failedOverKept = null;
    hoverIndex = null;
    const { from, to } = activeRange();
    const interval = intervalFor(from, to);
    const include = forciblyIncludeAll;
    const period = periodKey();
    const nwKey = period && `net-worth:${period}`;
    const flowKey = period && `sankey:${period}:${include ? "all" : "cashflow"}`;

    const answers = Promise.all([
      keep(nwKey, () => api.GET("/api/reports/net-worth", { params: { query: { from, to, interval } } })),
      keep(flowKey, () =>
        api.GET("/api/reports/sankey", { params: { query: { from, to, include_excluded_from_cashflow: include } } }),
      ),
    ]);
    // The last-known answer for this period, drawn now and replaced when the server answers.
    // Both or neither: a kept chart beside a spinner reads as half a page that failed. Drawn
    // after the requests above are on the wire, not before: the charts are the most expensive
    // render in the app, and time spent on them first is time added to the fresh figures.
    const keptNw = lastKnown<Schemas["NetWorthSeries"]>(nwKey);
    const keptFlow = lastKnown<Schemas["SankeyGraph"]>(flowKey);
    const kept = keptNw && keptFlow ? Math.min(keptNw.at, keptFlow.at) : null;
    if (keptNw && keptFlow) {
      nw = keptNw.data;
      sankey = keptFlow.data;
    }
    stale = nw !== null;

    try {
      const [a, b] = await answers;
      if (mine !== loadSeq) return;
      if ((a.error || b.error) && kept !== null) {
        failedOverKept = kept;
        return;
      }
      nw = a.data ?? null;
      sankey = b.data ?? null;
      stale = false;
      if (a.error || b.error) error = "Failed to load reports.";
    } catch (e) {
      if (mine !== loadSeq) return;
      // Offline: `fetch` throws. Over a kept answer, keep it and say how old it is.
      if (kept !== null) failedOverKept = kept;
      else error = e instanceof Error ? e.message : String(e);
    } finally {
      if (mine === loadSeq) loading = false;
    }
  }

  $effect(() => {
    // Reload whenever the global filters change (preset or brush window) — and only then:
    // `load` reads what is already drawn, which must not become a reason to load again.
    filters.range;
    filters.custom;
    forciblyIncludeAll;
    untrack(load);
  });
  // And after an edit made while this page is showing — the account panel's "New account" is
  // beside it — since the figures drawn here predate it.
  onMount(() => onMutationSettled(load));

  /** Bank connections whose stale balances affect both reports. */
  let providers = $state<Schemas["Provider"][]>([]);
  onMount(async () => {
    // Silent on failure: this is a footnote about the page, and a household with no connections
    // at all is the common case. A broken request must not put an error banner over working
    // charts.
    const { data } = await api.GET("/api/providers", {});
    providers = data ?? [];
  });
  const currency = $derived(sankey?.currency ?? nw?.currency ?? "NZD");
  const points = $derived((nw?.points ?? []).map((p) => ({ x: p.as_of, y: p.net_worth_minor })));
  const latest = $derived(nw?.points.at(-1) ?? null);
  const first = $derived(nw?.points[0] ?? null);

  // The point feeding the headline stat: whatever the chart cursor is over, else the latest.
  let hoverIndex = $state<number | null>(null);
  const activePoint = $derived(
    (hoverIndex != null ? nw?.points[hoverIndex] : null) ?? latest
  );
  const activeChange = $derived(
    activePoint && first ? activePoint.net_worth_minor - first.net_worth_minor : 0
  );
  const inspecting = $derived(hoverIndex != null && nw != null && hoverIndex < nw.points.length);

  // Smoothly tween the headline numbers so scrubbing the chart animates them.
  // First real value snaps in (duration 0) so the at-rest view is stable.
  const tNet = new Tween(0, { duration: 260, easing: cubicOut });
  const tAssets = new Tween(0, { duration: 260, easing: cubicOut });
  const tLiab = new Tween(0, { duration: 260, easing: cubicOut });
  const tChange = new Tween(0, { duration: 260, easing: cubicOut });
  let primed = false;
  $effect(() => {
    const p = activePoint;
    if (!p) return;
    const opts = primed ? undefined : { duration: 0 };
    tNet.set(p.net_worth_minor, opts);
    tAssets.set(p.assets_minor, opts);
    tLiab.set(p.liabilities_minor, opts);
    tChange.set(activeChange, opts);
    primed = true;
  });

  const cashIn = $derived((sankey?.links ?? []).filter((l) => l.target === "center" && l.source !== "deficit").reduce((sum, l) => sum + l.value_minor, 0));
  const cashOut = $derived((sankey?.links ?? []).filter((l) => l.source === "center" && l.target !== "savings").reduce((sum, l) => sum + l.value_minor, 0));
  const sankeyLinks = $derived((sankey?.links ?? []).map((l) => ({ ...l, value: l.value_minor })));

  function goToCategory(categoryId: number | null, kind?: "income" | "expense") {
    filters.includeExcludedFromCashflow = forciblyIncludeAll;
    const p = new URLSearchParams(periodLinkParams());
    p.set("cashflow", "1");
    if (forciblyIncludeAll) p.set("include_excluded", "1");
    p.set("category", categoryId == null ? "none" : String(categoryId));
    if (kind) p.set("type", kind);
    navigate(`/transactions?${p.toString()}`);
  }

  /** Keep the chart period when opening an account, including the default period. */
  function goToAccountInPeriod(accountId: number, kind?: "income" | "expense") {
    filters.includeExcludedFromCashflow = forciblyIncludeAll;
    const p = new URLSearchParams(periodLinkParams());
    if (!p.has("range") && !p.has("start")) p.set("range", filters.range);
    p.set("cashflow", "1");
    if (forciblyIncludeAll) p.set("include_excluded", "1");
    p.set("cashflow_account", String(accountId));
    if (kind) p.set("type", kind);
    navigate(`/transactions?${p.toString()}`);
  }

  const openFlow = (t: SankeyTarget) =>
    t.t === "account" ? goToAccountInPeriod(t.accountId, t.kind) : goToCategory(t.categoryId, t.kind);
</script>

{#if error}
  <div class="error-banner" style="margin-bottom:16px">{error}</div>
{/if}
{#if failedOverKept !== null}
  <LastKnownNote at={failedOverKept} />
{/if}

<StaleFeedNotice {providers} href="#/settings/providers" />

<svelte:window
  onkeydown={(e) => {
    if (e.key === "Escape") flowExpanded = false;
  }}
/>

<div class="grid cards" data-stale={stale} aria-busy={stale && loading}>
  <section class="card">
    <div class="card-title">
      <h2>Net worth</h2>
      {#if latest}
        <span class="badge">
          <span class="delta" class:pos={activeChange >= 0} class:neg={activeChange < 0}>
            {activeChange >= 0 ? "▲" : "▼"}
            {formatMoney(Math.round(Math.abs(tChange.current)), currency)}
          </span>
          {inspecting && activePoint ? `to ${formatDate(activePoint.as_of)}` : "this period"}
        </span>
      {/if}
    </div>
    {#if latest && activePoint}
      <div class="stat" class:live={inspecting} style="margin-bottom:10px">
        <div class="value tabular">{formatMoney(Math.round(tNet.current), currency)}</div>
        <div class="label">
          {#if inspecting}<span class="on">{formatDate(activePoint.as_of)}</span> · {/if}assets
          {formatMoney(Math.round(tAssets.current), currency)} · liabilities
          {formatMoney(Math.round(tLiab.current), currency)}
        </div>
      </div>
    {/if}
    <LineChart
      {points}
      {currency}
      onhover={(i) => (hoverIndex = i)}
      onbrush={(r) => (filters.custom = { from: r.from, to: r.to })}
    />
    <!-- Accounts the series could not convert are missing from every point above; saying so
         is the difference between an incomplete figure and a wrong one. -->
    <FxNotice unconverted={nw?.unconverted ?? []} ratesAsOf={nw?.rates_as_of} {currency} />
  </section>

  {#if sankey}
    <section class="card">
      <div class="card-title">
        <h2>Money flow</h2>
        <div class="row" style="gap:10px">
          <label class="row small"><input type="checkbox" bind:checked={forciblyIncludeAll} /> Forcibly Include All</label>
          <!-- The chart shows as many category levels as the width can render legibly, so a
               narrow card gets fewer. This is where the rest of them live. -->
          <button type="button" class="btn btn-sm" onclick={() => (flowExpanded = true)}>Expand</button>
        </div>
      </div>
      <div class="cash-summary">
        <span>Cash in <strong>{formatMoney(cashIn, currency)}</strong></span>
        <span>Cash out <strong>{formatMoney(cashOut, currency)}</strong></span>
        <span class:pos={cashIn >= cashOut} class:neg={cashIn < cashOut}>
          {cashIn >= cashOut ? "Cash left over" : "Cash shortfall"}
          <strong>{formatMoney(Math.abs(cashIn - cashOut), currency)}</strong>
        </span>
      </div>
      <!-- One month's row would only repeat the summary above it, figure for figure. -->
      {#if sankey.months.length > 1}
      <table aria-label="Monthly cashflow">
        <thead><tr><th>Month</th><th>Cash in</th><th>Cash out</th><th>Left over / shortfall</th></tr></thead>
        <tbody>
          {#each sankey.months as m}
            <tr>
              <td>{m.month}</td>
              <td>{formatMoney(m.inflow_minor, currency)}</td>
              <td>{formatMoney(m.outflow_minor, currency)}</td>
              <td class:pos={m.inflow_minor >= m.outflow_minor} class:neg={m.inflow_minor < m.outflow_minor}>
                {formatMoney(m.inflow_minor - m.outflow_minor, currency)}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
      {/if}
      {#if sankey.links.length}
      <Sankey
        nodes={sankey.nodes}
        links={sankeyLinks}
        format={(v) => formatMoney(v, currency)}
        onselect={openFlow}
      />
      {:else}<p class="muted">No cash movements in this period.</p>{/if}
      <FxNotice unconverted={sankey.unconverted ?? []} currency={sankey.currency} />
    </section>
  {/if}

  {#if flowExpanded && sankey}
    <div
      class="overlay"
      role="presentation"
      onclick={(e) => {
        if (e.target === e.currentTarget) flowExpanded = false;
      }}
    >
      <div class="modal" role="dialog" aria-modal="true" aria-label="Money flow">
        <div class="card-title">
          <h2>Money flow</h2>
          <div class="row" style="gap:10px">
            <button type="button" class="btn btn-sm" onclick={() => (flowExpanded = false)}>Close</button>
          </div>
        </div>
        <Sankey
          nodes={sankey.nodes}
          links={sankeyLinks}
          height="calc(85dvh - 72px)"
          format={(v) => formatMoney(v, currency)}
          onselect={(t) => {
            flowExpanded = false;
            openFlow(t);
          }}
        />
      </div>
    </div>
  {/if}


</div>

{#if loading && !nw}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{/if}

<style>
  /* Expanded money-flow view. Mirrors the overlay/modal shell the account modals use, but
     sized to the viewport rather than a form: the whole point is horizontal room. */
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    align-items: center;
    justify-content: center;
    /* Turned on its side — which is exactly when someone opens this to get the width — an
       iPhone has the Dynamic Island against one edge. */
    padding: max(16px, env(safe-area-inset-top)) max(16px, env(safe-area-inset-right))
      max(16px, env(safe-area-inset-bottom)) max(16px, env(safe-area-inset-left));
    background: rgba(0, 0, 0, 0.45);
    backdrop-filter: blur(2px);
  }
  .overlay .modal {
    display: flex;
    flex-direction: column;
    /* `100%` is the overlay's padded box, so the insets above actually hold. */
    width: min(1650px, 96vw, 100%);
    padding: 16px;
    border-radius: var(--r-lg);
    border: 1px solid var(--border-strong);
    background: var(--bg-elev);
    box-shadow: 0 20px 50px rgba(0, 0, 0, 0.35);
  }

  .cards { gap: 16px; }
  /* Stale, this page dims its figures rather than whole cards: a dimmed checkbox or Expand
     button reads as disabled, and Expand works without the network. Opacity multiplies down the
     tree, so the grid itself has to stay at 1 for the titles to escape it. */
  .cards[data-stale="true"] { opacity: 1; }
  .cards[data-stale="true"] .card > :global(:not(.card-title)),
  .cards[data-stale="true"] .badge { opacity: 0.55; }
  /* Three figures on one line down to a small phone: the type shrinks with the card's width
     (cqi), and each figure is never narrower than its own unbroken text, so the row wraps only
     once even the smallest size cannot fit. */
  .cash-summary { container-type: inline-size; display: flex; flex-wrap: wrap; gap: 12px; margin-bottom: 16px; }
  .cash-summary > span { flex: 1 0 auto; white-space: nowrap; font-size: clamp(11px, 3.6cqi, 14px); }
  .cash-summary strong { display: block; font-size: clamp(13px, 4.6cqi, 20px); font-variant-numeric: tabular-nums; }
  table { width: 100%; margin-bottom: 20px; font-variant-numeric: tabular-nums; }
  th, td { text-align: right; }
  th:first-child, td:first-child { text-align: left; }
  .pos { color: var(--positive); }
  .neg { color: var(--negative); }
  @container main (max-width: 520px) { th, td { padding: 6px 3px; font-size: 11px; } }

  /* Headline stat + badge shift subtly while the chart is being inspected. */
  .badge {
    gap: 0.34em; /* space between the coloured delta and the muted suffix */
  }
  .badge .delta {
    font-weight: 620;
    transition: color 0.18s ease;
  }
  .badge .delta.pos {
    color: var(--positive);
  }
  .badge .delta.neg {
    color: var(--negative);
  }
  .stat .value {
    transition: color 0.18s ease;
  }
  .stat.live .value {
    color: var(--accent);
  }
  .stat .label .on {
    color: var(--text-muted);
    font-weight: 600;
  }

</style>
