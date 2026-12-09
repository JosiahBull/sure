<script lang="ts">
  import { onMount } from "svelte";
  import { api, formatMoney, type Schemas } from "../lib/api";
  import {
    kindLabel,
    metaSummary,
    showsInstitution,
    remainingBorrowing,
    loanPaidOffPct,
    takesBankCsv,
  } from "../lib/accountMeta";
  import AccountForm from "../lib/AccountForm.svelte";
  import EquityPanel from "../lib/EquityPanel.svelte";
  import PropertyPanel from "../lib/PropertyPanel.svelte";
  import ValuationPanel from "../lib/ValuationPanel.svelte";
  import BrokeragePanel from "../lib/BrokeragePanel.svelte";
  import StudentLoanPanel from "../lib/StudentLoanPanel.svelte";
  import ImportPanel from "../lib/ImportPanel.svelte";
  import FxNotice from "../lib/FxNotice.svelte";
  import Icon from "../lib/Icon.svelte";
  import Sheet from "../lib/Sheet.svelte";
  import SwipeRow from "../lib/SwipeRow.svelte";
  import { navigate } from "../lib/router.svelte";
  import { balances, refresh as refreshBalances } from "../lib/balances.svelte";
  import {
    people,
    refresh as refreshPeople,
    ownershipLabel,
    ownershipColor,
    ownershipOptions,
    ownershipFromKey,
    placeholders,
  } from "../lib/people.svelte";

  let currencies = $state<Schemas["Currency"][]>([]);
  let accounts = $state<Schemas["Account"][]>([]);
  let error = $state<string | null>(null);
  let loading = $state(true);
  let showAdd = $state(false);
  // Which account each sheet is about. A row opens `detail` (the account's own menu); that menu,
  // or a swipe on the row, opens one of the other three in its place.
  let detail = $state<number | null>(null);
  let editing = $state<number | null>(null);
  let expanded = $state<number | null>(null);
  let confirmDelete = $state<number | null>(null);
  let delError = $state<string | null>(null);
  let delBusy = $state(false);
  let openSwipe = $state<number | null>(null);

  type Row = NonNullable<typeof balances.data>["accounts"][number];
  const rowById = $derived(new Map((balances.data?.accounts ?? []).map((a) => [a.account_id, a])));
  const detailRow = $derived(detail === null ? null : (rowById.get(detail) ?? null));
  const expandedRow = $derived(expanded === null ? null : (rowById.get(expanded) ?? null));
  const deletingRow = $derived(confirmDelete === null ? null : (rowById.get(confirmDelete) ?? null));

  /** What the account's own panel is called: the thing you go there to do. */
  function panelLabel(a: Row): string | null {
    switch (a.kind) {
      case "brokerage":
      case "shares_nz":
      case "shares_us":
      case "shares_private":
        return "Holdings";
      case "crypto":
        return "Value";
      case "student_loan":
        return "Import";
      default:
        if (takesBankCsv(a.kind)) return "Import";
        return a.class === "asset" ? "Equity" : "Value";
    }
  }

  /** The muted line under an account's name: what it is, whose it is, where it is. */
  function subtitle(a: Row): string {
    const full = byId.get(a.account_id);
    const parts = [kindLabel(a.kind)];
    if (full && people.list.length > 0) parts.push(ownershipLabel(full.ownership));
    const inst = showsInstitution(a.kind) ? full?.institution : null;
    if (inst) parts.push(inst);
    const summary = metaSummary(a.kind, full?.metadata);
    if (summary) parts.push(summary);
    // The metadata summary can restate the type ("Savings · … · Savings"); say each thing once.
    const seen = new Set<string>();
    return parts
      .flatMap((p) => p.split(" · "))
      .filter((p) => {
        const k = p.trim().toLowerCase();
        if (!k || seen.has(k)) return false;
        seen.add(k);
        return true;
      })
      .join(" · ");
  }

  function openDetail(id: number) {
    openSwipe = null;
    delError = null;
    detail = id;
  }
  function openEdit(id: number) {
    openSwipe = null;
    detail = null;
    showAdd = false;
    editing = id;
  }
  function openPanel(id: number) {
    detail = null;
    expanded = id;
  }

  const CLASSES = [
    { key: "cash", label: "Cash" },
    { key: "investment", label: "Investments" },
    { key: "asset", label: "Assets" },
    { key: "liability", label: "Liabilities" },
  ];

  const byId = $derived(new Map(accounts.map((a) => [a.id, a])));
  const editingAccount = $derived(editing === null ? null : (byId.get(editing) ?? null));

  async function load() {
    loading = true;
    const [, , c, a] = await Promise.all([
      refreshBalances(),
      refreshPeople(),
      api.GET("/api/currencies", {}),
      api.GET("/api/accounts", {}),
    ]);
    currencies = c.data ?? [];
    accounts = a.data ?? [];
    loading = false;
  }
  onMount(load);

  // Accounts predating the household feature were handed to a placeholder person, because the
  // migration couldn't know whose they were and every account has to name someone. This is the
  // prompt to resolve that; it disappears once the placeholder owns nothing (or is renamed,
  // which is the other way of answering — "they were all mine").
  const placeholderIds = $derived(new Set(placeholders().map((p) => p.id)));
  const placeholderOwned = $derived(
    accounts.filter((a) => a.ownership.kind === "person" && placeholderIds.has(a.ownership.person_id)),
  );
  let bulkOwner = $state("");
  let bulkBusy = $state(false);
  let bulkError = $state<string | null>(null);

  async function attributePlaceholderAccounts() {
    if (!bulkOwner || placeholderOwned.length === 0) return;
    bulkBusy = true;
    bulkError = null;
    const { error: e } = await api.POST("/api/accounts/ownership", {
      body: {
        account_ids: placeholderOwned.map((a) => a.id),
        ownership: ownershipFromKey(bulkOwner),
      },
    });
    bulkBusy = false;
    if (e) {
      bulkError =
        (e as { error?: { message?: string } }).error?.message ?? "Couldn't attribute these accounts.";
      return;
    }
    bulkOwner = "";
    load();
  }

  const inClass = (cls: string) => (balances.data?.accounts ?? []).filter((a) => a.class === cls);

  function saved() {
    showAdd = false;
    editing = null;
    load();
  }

  // Jump to the transactions page filtered to just this account (mirrors Dashboard's
  // goToCategory, which does the same for a category slice).
  function goToAccount(accountId: number) {
    navigate(`/transactions?account=${accountId}`);
  }

  function askDelete(id: number) {
    openSwipe = null;
    detail = null;
    editing = null;
    delError = null;
    confirmDelete = id;
  }
  // Restate nothing: this is its own endpoint precisely so a single switch doesn't have to
  // re-send (and re-validate) a whole account. Reload rather than patch local state, so the
  // "Net worth" figure in the header comes from the server that computed it.
  async function toggleNetWorth(accountId: number, excluded: boolean) {
    const { error: e } = await api.PUT("/api/accounts/{id}/excluded-from-net-worth", {
      params: { path: { id: accountId } },
      body: { excluded_from_net_worth: excluded },
    });
    if (e) {
      delError = "Couldn't change whether this account counts toward net worth.";
      return;
    }
    load();
  }
  async function del(id: number) {
    delError = null;
    delBusy = true;
    const { error: e } = await api.DELETE("/api/accounts/{id}", { params: { path: { id } } });
    delBusy = false;
    if (e) {
      // e.g. 409 when debts are still secured against this asset — keep the panel open.
      delError = (e as { error?: { message?: string } }).error?.message ?? "Couldn't delete this account.";
      return;
    }
    confirmDelete = null;
    if (expanded === id) expanded = null;
    if (editing === id) editing = null;
    load();
  }
</script>

<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <div>
    <h1 style="font-size:20px">Accounts</h1>
    {#if balances.data}
      <div class="muted small">
        Net worth <strong class="tabular" style="color:var(--text)"
          >{formatMoney(balances.data.total_minor, balances.data.currency)}</strong
        >
      </div>
      <!-- An account whose currency has no rate is still listed below at its own-currency
           balance — it is only this roll-up it cannot join. The one exception is an account
           holding *several* currencies where one of them has no rate: it has no own-currency
           balance to show either, so it is absent from the list and named here instead. -->
      <FxNotice
        unconverted={balances.data.unconverted}
        ratesAsOf={balances.data.rates_as_of}
        currency={balances.data.currency}
      />
    {/if}
  </div>
  <div class="row wrap" style="gap:6px">
    <a class="btn btn-sm" href="#/settings/import">Import</a>
    <button class="btn btn-primary btn-sm" onclick={() => ((showAdd = !showAdd), (editing = null))}>
      {showAdd ? "Close" : "+ Add account"}
    </button>
  </div>
</div>

{#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}

{#if placeholderOwned.length > 0}
  <div class="attribute-banner">
    <div class="col" style="gap:2px;min-width:0">
      <strong class="small"
        >{placeholderOwned.length}
        {placeholderOwned.length === 1 ? "account is" : "accounts are"} still owned by a placeholder</strong
      >
      <span class="small faint">
        Attribute them all at once here, set each one from its Edit form, or rename the
        placeholder on the Household page if they're all one person's.
      </span>
    </div>
    <div class="row" style="gap:8px;margin-left:auto;flex-wrap:wrap">
      <select
        class="select"
        bind:value={bulkOwner}
        aria-label="Attribute the placeholder's accounts to"
      >
        <option value="">Choose an owner…</option>
        {#each ownershipOptions().filter((o) => !placeholderIds.has(Number(o.key.slice(7)))) as o (o.key)}
          <option value={o.key}>{o.label}</option>
        {/each}
      </select>
      <button
        class="btn btn-primary btn-sm"
        disabled={!bulkOwner || bulkBusy}
        onclick={attributePlaceholderAccounts}
      >
        {bulkBusy ? "Saving…" : `Attribute all ${placeholderOwned.length}`}
      </button>
    </div>
    {#if bulkError}<div class="error-banner" style="flex-basis:100%">{bulkError}</div>{/if}
  </div>
{/if}

{#if showAdd}
  <AccountForm {currencies} {accounts} onsave={saved} oncancel={() => (showAdd = false)} />
{/if}

{#if loading && !balances.data}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{:else}
  <div class="grid" style="gap:14px">
    {#each CLASSES as cls}
      {@const list = inClass(cls.key)}
      {#if list.length}
        <section class="card acct-card">
          <h2>{cls.label}</h2>
          <div class="acct-list">
            {#each list as a (a.account_id)}
              {@const full = byId.get(a.account_id)}
              {@const remaining = remainingBorrowing(a.kind, full?.metadata, a.value_minor)}
              {@const paidOffPct = loanPaidOffPct(a.kind, full?.metadata, a.value_minor)}
              {@const isPlaceholder =
                full?.ownership.kind === "person" && placeholderIds.has(full.ownership.person_id)}
              {@const ownerColor = full && people.list.length > 0 && !isPlaceholder ? ownershipColor(full.ownership) : null}
              {@const money = formatMoney(a.value_minor, a.currency_code)}
              <SwipeRow
                open={openSwipe === a.account_id}
                onopen={() => (openSwipe = a.account_id)}
                onclose={() => {
                  if (openSwipe === a.account_id) openSwipe = null;
                }}
                onfull={() => askDelete(a.account_id)}
              >
                {#snippet actions()}
                  <button type="button" class="sw-edit" onclick={() => openEdit(a.account_id)}>Edit</button>
                  <button type="button" class="sw-del" onclick={() => askDelete(a.account_id)}>Delete</button>
                {/snippet}
                <div class="acct" class:excluded={a.excluded_from_net_worth}>
                  <button
                    type="button"
                    class="acct-tap"
                    aria-label="{a.name}, {money}"
                    aria-haspopup="dialog"
                    onclick={() => openDetail(a.account_id)}
                  >
                    <span class="l1">
                      <span class="name ell">{a.name}</span>
                      <span class="value tabular" class:neg={a.value_minor < 0}>{money}</span>
                    </span>
                    <span class="l2">
                      {#if ownerColor}<span class="dot" style="--c:{ownerColor}" aria-hidden="true"></span>{/if}
                      <span class="sub ell">{subtitle(a)}</span>
                      {#if a.excluded_from_net_worth}
                        <span class="flag">not in net worth</span>
                      {:else if paidOffPct !== null}
                        <span class="flag tabular">{Math.round(paidOffPct)}% repaid</span>
                      {:else if remaining !== null}
                        <span class="flag tabular">{formatMoney(remaining, a.currency_code)} left</span>
                      {/if}
                    </span>
                  </button>
                  <span class="chev" aria-hidden="true"><Icon name="chevron-right" size={18} /></span>
                </div>
              </SwipeRow>
            {/each}
          </div>
        </section>
      {/if}
    {/each}
    {#if (balances.data?.accounts ?? []).length === 0}
      <div class="empty">No accounts yet — add one to get started.</div>
    {/if}
  </div>
{/if}

<!-- The account's own menu, as a settings app would show it: one switch for the one fact you
     can flip in place, and a line for each thing that has a screen of its own. -->
<Sheet
  open={detailRow !== null}
  title={detailRow?.name ?? "Account"}
  onclose={() => (detail = null)}
>
  {#if detailRow}
    {@const a = detailRow}
    {@const full = byId.get(a.account_id)}
    {@const remaining = remainingBorrowing(a.kind, full?.metadata, a.value_minor)}
    {@const paidOffPct = loanPaidOffPct(a.kind, full?.metadata, a.value_minor)}
    {@const label = panelLabel(a)}
    <div class="d-head">
      <div class="d-value tabular" class:neg={a.value_minor < 0}>{formatMoney(a.value_minor, a.currency_code)}</div>
      <div class="small muted">{subtitle(a)}</div>
      {#if paidOffPct !== null || remaining !== null}
        <div class="small faint tabular">
          {[
            paidOffPct !== null ? `${Math.round(paidOffPct)}% repaid` : null,
            remaining !== null ? `${formatMoney(remaining, a.currency_code)} remaining` : null,
          ]
            .filter(Boolean)
            .join(" · ")}
        </div>
      {/if}
    </div>
    {#if delError}<div class="error-banner" style="margin-bottom:12px">{delError}</div>{/if}
    <ul class="menu-list">
      <li>
        <!-- Stored as the exclusion, rendered as the inclusion: a switch that is on when the
             thing is off reads backwards. `checked` = counted. -->
        <label class="menu-switch">
          <span>Count toward net worth</span>
          <span class="switch">
            <input
              type="checkbox"
              checked={!a.excluded_from_net_worth}
              onchange={() => toggleNetWorth(a.account_id, !a.excluded_from_net_worth)}
              aria-label="Count {a.name} toward net worth"
            />
            <span class="track"></span>
          </span>
        </label>
      </li>
    </ul>
    <ul class="menu-list">
      <li>
        <button type="button" onclick={() => goToAccount(a.account_id)}>
          <span class="grow">Transactions</span><Icon name="chevron-right" size={18} />
        </button>
      </li>
      {#if label}
        <li>
          <button type="button" onclick={() => openPanel(a.account_id)}>
            <span class="grow">{label}</span><Icon name="chevron-right" size={18} />
          </button>
        </li>
      {/if}
      <li>
        <button type="button" onclick={() => openEdit(a.account_id)}>
          <span class="grow">Edit details</span><Icon name="chevron-right" size={18} />
        </button>
      </li>
    </ul>
    <ul class="menu-list">
      <li>
        <button type="button" class="danger" onclick={() => askDelete(a.account_id)}>Delete account</button>
      </li>
    </ul>
  {/if}
</Sheet>

<Sheet
  open={editingAccount !== null}
  title="Edit account"
  closeLabel="Cancel"
  onclose={() => (editing = null)}
>
  {#if editingAccount}
    <div class="sheet-main">
      <AccountForm account={editingAccount} {currencies} {accounts} onsave={saved} oncancel={() => (editing = null)} />
    </div>
  {/if}
</Sheet>

<Sheet
  open={expandedRow !== null}
  title={expandedRow ? `${expandedRow.name} · ${panelLabel(expandedRow)}` : ""}
  onclose={() => (expanded = null)}
>
  {#if expandedRow}
    {@const a = expandedRow}
    <div class="sheet-main">
      {#if a.kind === "brokerage"}
        <BrokeragePanel accountId={a.account_id} onchange={load} />
      {:else if a.kind === "shares_nz" || a.kind === "shares_us"}
        <!-- A single listed holding is the same units × price model as a platform, with one
             ticker in it: the lots ledger carries the quantity and the price feed (which already
             polls this account's ticker) carries the price. It gets no importer, because there is
             no platform export to import — trades are typed in under Activity. -->
        <BrokeragePanel accountId={a.account_id} importable={false} onchange={load} />
      {:else if a.kind === "shares_private"}
        <EquityPanel accountId={a.account_id} onchange={load} />
      {:else if a.kind === "student_loan"}
        <StudentLoanPanel accountId={a.account_id} onchange={load} />
      {:else if takesBankCsv(a.kind)}
        <ImportPanel accountId={a.account_id} currency={a.currency_code} onchange={load} />
      {:else if a.class === "asset"}
        <PropertyPanel accountId={a.account_id} onchange={load} />
      {/if}
      {#if a.class !== "asset" &&
        a.kind !== "brokerage" &&
        a.kind !== "shares_private" &&
        a.kind !== "shares_nz" &&
        a.kind !== "shares_us"}
        <ValuationPanel accountId={a.account_id} accountClass={a.class} currency={a.currency_code} onchange={load} />
      {/if}
    </div>
  {/if}
</Sheet>

<Sheet
  open={deletingRow !== null}
  title="Delete account?"
  closeLabel="Cancel"
  onclose={() => ((confirmDelete = null), (delError = null))}
>
  {#if deletingRow}
    <p class="d-warn">
      <strong>{deletingRow.name}</strong> and its transactions will be removed permanently.
    </p>
    {#if delError}<div class="error-banner">{delError}</div>{/if}
  {/if}
  {#snippet footer()}
    <button
      type="button"
      class="btn btn-danger btn-block"
      disabled={delBusy}
      onclick={() => confirmDelete !== null && del(confirmDelete)}
    >
      {delBusy ? "Deleting…" : "Delete"}
    </button>
  {/snippet}
</Sheet>

<style>
  /* An iOS-style list: each account is one tappable cell — name and balance, then a muted line
     saying what it is — and everything you can do to it is one tap (or one swipe) further in.
     The rhythm is the transaction list's, so the two pages read as one app. */
  .acct-card {
    padding-bottom: 6px;
  }
  .acct-list {
    margin: 0 calc(-1 * var(--card-pad, 18px));
  }
  .acct {
    position: relative;
    display: flex;
    align-items: center;
    background: var(--surface);
  }
  /* The hairline is inset to where the text starts, as iOS draws it, and the last row has none. */
  .acct::after {
    content: "";
    position: absolute;
    left: var(--card-pad, 18px);
    right: 0;
    bottom: 0;
    height: 1px;
    background: var(--border);
  }
  :global(.acct-list > .swipe:last-child .acct::after) {
    display: none;
  }
  .acct-tap {
    all: unset;
    box-sizing: border-box;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 58px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 3px;
    padding: 9px 4px 9px var(--card-pad, 18px);
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }
  .acct:has(.acct-tap:active) {
    background: var(--hover);
  }
  /* Only where there is a pointer to hover with: on a phone `:hover` sticks to the last row
     tapped, long after the sheet it opened has closed. */
  @media (hover: hover) {
    .acct:hover {
      background: var(--hover);
    }
  }
  .acct-tap:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .l1,
  .l2 {
    display: flex;
    align-items: baseline;
    gap: 12px;
    min-width: 0;
  }
  .name {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 15px;
    font-weight: 550;
  }
  .value {
    flex: none;
    font-size: 15px;
    font-weight: 600;
  }
  .l2 {
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .sub {
    flex: 1 1 auto;
    min-width: 0;
  }
  /* The owner is a colour and a word, like a transaction's category: the dot carries the
     colour, the word stays legible in the text colour. */
  .dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--c);
  }
  .flag {
    flex: none;
    font-size: 12px;
    color: var(--text-faint);
  }
  .excluded .value {
    color: var(--text-muted);
  }
  .chev {
    flex: none;
    display: flex;
    padding: 0 calc(var(--card-pad, 18px) - 6px) 0 4px;
    color: var(--text-faint);
  }

  /* ---- Sheets ---------------------------------------------------------------------------- */
  .d-head {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    margin: 2px 0 16px;
    text-align: center;
  }
  .d-value {
    font-size: 26px;
    font-weight: 680;
    letter-spacing: -0.02em;
  }
  .d-warn {
    margin: 4px 0 8px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .menu-list {
    list-style: none;
    margin: 0 0 12px;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--r);
    background: var(--surface);
  }
  .menu-list li + li {
    border-top: 1px solid var(--border);
  }
  .menu-list button,
  .menu-switch {
    all: unset;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 50px;
    padding: 0 16px;
    font-size: 16px;
    color: var(--text);
    cursor: pointer;
  }
  .menu-list button :global(svg) {
    color: var(--text-faint);
  }
  .menu-list button:active {
    background: var(--hover);
  }
  .menu-list button:focus-visible,
  .menu-switch:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .menu-list .danger {
    justify-content: center;
    color: var(--negative);
  }
  .menu-switch {
    justify-content: space-between;
  }
  /* A sheet is moved to <body>, out of the page's `main` size container, and these panels lay
     themselves out with `@container main` queries. Without one of their own they would size to
     nothing and take their widest layout inside a phone-width sheet. */
  .sheet-main {
    container: main / inline-size;
  }
  .btn-block {
    width: 100%;
    justify-content: center;
  }
  :global(.swipe) .sw-edit {
    background: color-mix(in srgb, var(--text) 42%, var(--bg));
  }
  :global(.swipe) .sw-del {
    background: var(--negative);
  }

  .attribute-banner {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    margin-bottom: 14px;
    padding: 12px 14px;
    border: 1px solid color-mix(in srgb, var(--accent) 30%, var(--border));
    border-radius: var(--r);
    background: color-mix(in srgb, var(--accent) 6%, transparent);
  }
  .col {
    display: flex;
    flex-direction: column;
  }
  .ell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
