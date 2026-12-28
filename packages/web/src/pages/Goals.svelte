<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Schemas } from "../lib/api";
  import { onMutationSettled } from "../lib/lastKnown";
  import FxNotice from "../lib/FxNotice.svelte";
  import { dollars, signedDollars, monthLabel, monthOf, duration, monthsBetween } from "../lib/goals";

  type Progress = Schemas["GoalProgress"];

  const RANGES = [
    { label: "6M", months: 6 },
    { label: "1Y", months: 12 },
    { label: "All", months: 120 },
  ] as const;

  let goals = $state<Schemas["Goal"][] | null>(null);
  let selected = $state<number | null>(null);
  let months = $state<number>(12);
  let progress = $state<Progress | null>(null);
  let error = $state<string | null>(null);
  let loading = $state(true);
  let seq = 0;

  async function loadGoals() {
    const { data, error: e } = await api.GET("/api/goals", {});
    if (e || !data) {
      error = "Failed to load goals.";
      loading = false;
      return;
    }
    goals = data;
    if (!data.some((g) => g.id === selected)) selected = data[0]?.id ?? null;
    if (selected === null) loading = false;
  }

  async function loadProgress(id: number, m: number) {
    const mine = ++seq;
    loading = true;
    error = null;
    const { data, error: e } = await api.GET("/api/goals/{id}/progress", {
      params: { path: { id }, query: { months: m } },
    });
    if (mine !== seq) return;
    if (e || !data) error = "Failed to load this goal's progress.";
    else progress = data;
    loading = false;
  }

  onMount(() => {
    loadGoals();
    return onMutationSettled(loadGoals);
  });
  $effect(() => {
    if (selected !== null) loadProgress(selected, months);
  });

  const ccy = $derived(progress?.currency);
  const current = $derived(progress?.months.at(-1) ?? null);
  const complete = $derived(progress?.months.filter((m) => m.complete) ?? []);
  const toGo = $derived(current ? current.needed_minor - current.left_over_minor : 0);
  const daysLeft = $derived(progress ? progress.days_in_month - progress.days_elapsed + 1 : 0);
  const hits = $derived(complete.filter((m) => m.left_over_minor >= m.needed_minor).length);
  const periodDelta = $derived(complete.reduce((s, m) => s + m.left_over_minor - m.needed_minor, 0));
  const pct = $derived(progress ? Math.min(100, (progress.saved_minor / progress.goal.target_minor) * 100) : 0);
  const target = $derived(progress ? monthOf(progress.goal.target_date) : null);
  const projected = $derived(progress?.projected_month ? monthOf(progress.projected_month) : null);
  const slip = $derived(projected && target ? monthsBetween(target, projected) : null);

  // ---- chart ----
  let width = $state(600);
  const H = 200;
  const PAD = { l: 52, r: 8, t: 10, b: 24 };
  const chart = $derived.by(() => {
    const ms = progress?.months ?? [];
    if (!ms.length) return null;
    const values = ms.flatMap((m) => [m.left_over_minor, m.needed_minor, 0]);
    let hi = Math.max(...values);
    let lo = Math.min(...values);
    const span = hi - lo || 1;
    hi += span * 0.08;
    if (lo < 0) lo -= span * 0.08;
    const innerW = Math.max(10, width - PAD.l - PAD.r);
    const bw = innerW / ms.length;
    const y = (v: number) => PAD.t + ((hi - v) / (hi - lo)) * (H - PAD.t - PAD.b);
    const step = niceStep((hi - lo) / 5);
    const ticks: number[] = [];
    for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) ticks.push(v);
    const labelEvery = Math.ceil(ms.length / Math.max(1, Math.floor(innerW / 44)));
    return { ms, bw, y, ticks, labelEvery };
  });

  function niceStep(raw: number): number {
    const mag = 10 ** Math.floor(Math.log10(Math.max(raw, 1)));
    const n = raw / mag;
    return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10) * mag;
  }

  function shortMoney(minor: number): string {
    const abs = Math.abs(minor / 100);
    const sign = minor < 0 ? "−" : "";
    if (abs >= 1_000_000) return `${sign}$${(abs / 1_000_000).toFixed(1)}M`;
    if (abs >= 1_000) return `${sign}$${(abs / 1_000).toFixed(abs >= 10_000 ? 0 : 1)}k`;
    return `${sign}$${abs.toFixed(0)}`;
  }

  let hover = $state<number | null>(null);
  const hovered = $derived(hover !== null && chart ? chart.ms[hover] : null);
</script>

{#if error}<div class="error-banner" style="margin-bottom:16px">{error}</div>{/if}

{#if goals && goals.length === 0}
  <section class="card empty-state">
    <h2>No goals yet</h2>
    <p class="muted">
      Set a target, a date and the accounts that count toward it. This page then shows what has to
      be left over each month to get there, and how each month went.
    </p>
    <a class="btn btn-primary" href="#/settings/goals">Add a goal</a>
  </section>
{:else if progress && current && target}
  {#if goals && goals.length > 1}
    <div class="row wrap" style="gap:6px;margin-bottom:14px" role="tablist" aria-label="Goal">
      {#each goals as g (g.id)}
        <button
          type="button"
          class="chip"
          class:active={g.id === selected}
          role="tab"
          aria-selected={g.id === selected}
          onclick={() => (selected = g.id)}>{g.name}</button
        >
      {/each}
    </div>
  {/if}

  <div class="grid goals" aria-busy={loading}>
    <section class="card">
      <div class="card-title">
        <h2>{monthOf(current.month).toLocaleDateString("en-NZ", { month: "long" })} so far</h2>
        <span class="small faint">{progress.days_elapsed} of {progress.days_in_month} days</span>
      </div>
      <div class="trio">
        <div class="stat">
          <div class="label">Left over</div>
          <div class="value tabular" class:neg={current.left_over_minor < 0}>{dollars(current.left_over_minor, ccy)}</div>
        </div>
        <div class="stat">
          <div class="label">Needed</div>
          <div class="value tabular">{dollars(current.needed_minor, ccy)}</div>
        </div>
        <div class="stat">
          {#if toGo > 0}
            <div class="label">To go</div>
            <div class="value tabular neg">{dollars(toGo, ccy)}</div>
            <div class="small faint">or {dollars(toGo / daysLeft, ccy)} a day less spending</div>
          {:else}
            <div class="label">Ahead</div>
            <div class="value tabular pos">{dollars(-toGo, ccy)}</div>
          {/if}
        </div>
      </div>
    </section>

    <section class="card">
      <div class="card-title">
        <h2>Left over vs needed</h2>
        <div class="row" style="gap:6px">
          {#each RANGES as r}
            <button type="button" class="chip" class:active={months === r.months} onclick={() => (months = r.months)}>{r.label}</button>
          {/each}
        </div>
      </div>
      <div class="chart" bind:clientWidth={width}>
        {#if chart}
          <svg {width} height={H} role="img" aria-label="Cash left over each month against what was needed">
            {#each chart.ticks as t}
              <line x1={PAD.l} x2={width - PAD.r} y1={chart.y(t)} y2={chart.y(t)} class="grid-line" class:zero={t === 0} />
              <text x={PAD.l - 8} y={chart.y(t) + 4} text-anchor="end" class="axis">{shortMoney(t)}</text>
            {/each}
            {#each chart.ms as m, i}
              {@const x = PAD.l + i * chart.bw}
              {@const w = Math.max(2, chart.bw * 0.64)}
              {@const bx = x + (chart.bw - w) / 2}
              {@const ok = m.left_over_minor >= m.needed_minor}
              {@const top = chart.y(Math.max(0, m.left_over_minor))}
              {@const bottom = chart.y(Math.min(0, m.left_over_minor))}
              <g
                role="presentation"
                onpointerenter={() => (hover = i)}
                onpointerleave={() => (hover = null)}
              >
                <rect x={x} y={PAD.t} width={chart.bw} height={H - PAD.t - PAD.b} fill="transparent" />
                <rect
                  x={bx}
                  y={top}
                  width={w}
                  height={Math.max(1, bottom - top)}
                  rx="3"
                  class="bar"
                  class:ok
                  class:live={!m.complete}
                  class:dim={hover !== null && hover !== i}
                />
                {#if !m.complete && !ok}
                  <rect x={bx} y={chart.y(m.needed_minor)} width={w} height={Math.max(0, top - chart.y(m.needed_minor))} rx="3" class="gap" />
                {/if}
                <line x1={x + 2} x2={x + chart.bw - 2} y1={chart.y(m.needed_minor)} y2={chart.y(m.needed_minor)} class="needed" />
                {#if i % chart.labelEvery === 0 || i === chart.ms.length - 1}
                  {@const d = monthOf(m.month)}
                  <text x={x + chart.bw / 2} y={H - 6} text-anchor="middle" class="axis"
                    >{d.getMonth() === 0 || i === 0 ? monthLabel(d) : monthLabel(d, false)}</text
                  >
                {/if}
              </g>
            {/each}
          </svg>
        {/if}
      </div>
      <div class="legend small">
        {#if hovered}
          <span><strong>{monthLabel(monthOf(hovered.month))}{hovered.complete ? "" : " so far"}</strong></span>
          <span>Left over <strong class="tabular">{dollars(hovered.left_over_minor, ccy)}</strong></span>
          <span>Needed <strong class="tabular">{dollars(hovered.needed_minor, ccy)}</strong></span>
          <span class:pos={hovered.left_over_minor >= hovered.needed_minor} class:neg={hovered.left_over_minor < hovered.needed_minor}>
            <strong class="tabular">{signedDollars(hovered.left_over_minor - hovered.needed_minor, ccy)}</strong>
          </span>
        {:else}
          <span class="key ok">Met what was needed</span>
          <span class="key short">Fell short</span>
          <span class="key line">Needed</span>
        {/if}
      </div>
      <FxNotice unconverted={progress.unconverted} currency={progress.currency} />
    </section>

    <section class="card summary">
      <div class="stat">
        <div class="label">Months on target</div>
        <div class="value tabular">{hits} of {complete.length}</div>
        <div class="small faint">complete months shown</div>
      </div>
      <div class="stat">
        <div class="label">Total +/−</div>
        <div class="value tabular" class:pos={periodDelta >= 0} class:neg={periodDelta < 0}>{signedDollars(periodDelta, ccy)}</div>
        <div class="small faint">left over minus needed</div>
      </div>
      <div class="stat progress">
        <div class="label">{progress.goal.name}</div>
        <div class="value tabular">{Math.floor(pct)}%</div>
        <div class="bar-track" aria-hidden="true"><i style="width:{pct}%"></i></div>
        <div class="small faint">
          {dollars(progress.saved_minor, ccy)} of {dollars(progress.goal.target_minor, ccy)} by {monthLabel(target)}
        </div>
        {#if projected && slip !== null}
          <div class="small" class:pos={slip <= 0} class:neg={slip > 0}>
            At your 6-month pace: {monthLabel(projected)}{slip > 0
              ? `, ${duration(slip)} late`
              : slip < 0
                ? `, ${duration(-slip)} early`
                : ""}
          </div>
        {:else if progress.average_left_over_minor !== null && progress.average_left_over_minor !== undefined}
          <div class="small neg">Not reached at your 6-month pace</div>
        {/if}
      </div>
    </section>
  </div>
{/if}

{#if loading && !progress && !(goals && goals.length === 0)}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{/if}

<style>
  .goals .card-title {
    margin-bottom: 10px;
  }
  /* The title row spaces itself; app.css's .card h2 margin would double it. */
  .goals .card-title h2 {
    margin-bottom: 0;
  }
  .goals .stat {
    gap: 2px;
  }
  .goals .stat .label {
    font-size: 11px;
  }
  .goals .stat .value {
    font-size: 22px;
  }
  .goals[aria-busy="true"] > * {
    opacity: 0.6;
  }
  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    max-width: 560px;
  }
  .trio,
  .summary {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 12px 16px;
  }
  .summary > .stat + .stat {
    border-left: 1px solid var(--border);
    padding-left: 16px;
  }
  @container main (max-width: 620px) {
    .goals .stat .value {
      font-size: 19px;
    }
    .goals .stat .label {
      font-size: 10px;
    }
    .trio {
      gap: 10px;
    }
    /* Two short figures side by side, and the goal's progress, which has a sentence to say, under them. */
    .summary {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .summary > .stat.progress {
      grid-column: 1 / -1;
      border-left: 0;
      padding-left: 0;
      border-top: 1px solid var(--border);
      padding-top: 12px;
    }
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
  .grid-line.zero {
    stroke: var(--border-strong);
  }
  .axis {
    font-size: 11px;
    fill: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .bar {
    fill: var(--negative);
    transition: opacity 0.12s;
  }
  .bar.ok {
    fill: var(--positive);
  }
  .bar.live {
    opacity: 0.5;
  }
  .bar.dim {
    opacity: 0.35;
  }
  .gap {
    fill: none;
    stroke: var(--negative);
    stroke-dasharray: 3 3;
  }
  .needed {
    stroke: var(--text-muted);
    stroke-width: 2;
    stroke-dasharray: 5 3;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 16px;
    margin-top: 8px;
    min-height: 21px;
    color: var(--text-muted);
  }
  .key::before {
    content: "";
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 3px;
    margin-right: 6px;
    vertical-align: -1px;
  }
  .key.ok::before {
    background: var(--positive);
  }
  .key.short::before {
    background: var(--negative);
  }
  .key.line::before {
    height: 0;
    border-top: 2px dashed var(--text-muted);
    border-radius: 0;
    vertical-align: 3px;
  }
  .bar-track {
    position: relative;
    height: 6px;
    margin: 4px 0 2px;
    border-radius: 99px;
    background: var(--bg-elev);
    overflow: hidden;
  }
  .bar-track i {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: 99px;
    background: var(--accent);
  }
  .tabular {
    font-variant-numeric: tabular-nums;
  }
</style>
