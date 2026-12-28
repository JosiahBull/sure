<script lang="ts">
  import { onMount } from "svelte";
  import { api, colorFor, formatDate, type Schemas } from "../lib/api";
  import { providerInitials, providerLabel } from "../lib/providerMeta";
  import ProviderConnectModal from "../lib/ProviderConnectModal.svelte";
  import StaleFeedNotice from "../lib/StaleFeedNotice.svelte";
  import ListRow from "../lib/ListRow.svelte";
  import Sheet from "../lib/Sheet.svelte";
  import DeleteSheet from "../lib/DeleteSheet.svelte";

  let providerKinds = $state<Schemas["ProviderKind"][]>([]);
  let providers = $state<Schemas["Provider"][]>([]);
  let accounts = $state<Schemas["Account"][]>([]);
  let currencies = $state<Schemas["Currency"][]>([]);
  let baseCurrency = $state("NZD");
  let loading = $state(true);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  const accountName = $derived(new Map(accounts.map((a) => [a.id, a.name])));
  const kindOf = $derived(new Map(providerKinds.map((k) => [k.kind, k])));

  // The connect/discovery flow lives in a modal rather than inline in the catalog card —
  // the card column is far too narrow for the link forms, and inline expansion pushed the
  // rest of the page down.
  let connectKind = $state<Schemas["ProviderKind"] | null>(null);

  // Existing-connection actions.
  let syncing = $state<number | null>(null);
  let syncingAll = $state(false);
  let confirmDelete = $state<number | null>(null);
  let delBusy = $state(false);
  // The connection whose sheet is open, and the row swiped open.
  let detail = $state<number | null>(null);
  let openSwipe = $state<number | null>(null);
  const detailProvider = $derived(detail === null ? null : (providers.find((p) => p.id === detail) ?? null));
  const deletingProvider = $derived(
    confirmDelete === null ? null : (providers.find((p) => p.id === confirmDelete) ?? null),
  );

  const autoSyncable = $derived(providers.filter((p) => !kindOf.get(p.kind)?.accepts_payload));

  function apiErrorMessage(e: unknown, fallback: string): string {
    return (e as { error?: { message?: string } })?.error?.message ?? fallback;
  }

  /**
   * What the badge on a connection says, from the last sync the server recorded.
   *
   * The row existing is not the same fact as the feed working, and this page used to conflate
   * them: every connection wore a green "Connected" for as long as it existed, so a bank the
   * upstream had retired — one whose balance had silently stopped moving — looked exactly like
   * one that synced an hour ago. `last_sync` is the server's answer to "what actually happened
   * last time", and these four states are the whole of it.
   *
   * `disconnected` is the one that needs a person. It is not a bad minute at the bank: the
   * connection behind the account was removed, expired, or re-authorised, and a re-authorisation
   * issues a new account id — so no amount of retrying repairs it, and the only fix is to link
   * the account again. Hence the explanation and the button rather than just a red dot.
   *
   * The `switch` has no `default` on purpose, and `strict` makes that load-bearing: a fourth
   * `SyncOutcome` regenerated into `schema.d.ts` fails `pnpm check` here with "Function lacks
   * ending return statement", which is this file's version of the exhaustive-match rule the Rust
   * side follows. A `default` would instead render the new state as whatever it fell back to.
   */
  type Health = { label: string; tone: "ok" | "idle" | "warn" | "bad"; detail?: string };

  function health(p: Schemas["Provider"]): Health {
    const last = p.last_sync;
    if (!last) return { label: "Not synced yet", tone: "idle" };
    switch (last.status) {
      case "ok":
        return { label: "Connected", tone: "ok" };
      case "disconnected":
        return { label: "Disconnected", tone: "bad", detail: last.detail ?? undefined };
      case "error":
        return { label: "Sync failing", tone: "warn", detail: last.detail ?? undefined };
    }
  }

  /** Re-link a retired connection: the same discovery dialog, opened on its kind. */
  function reconnect(p: Schemas["Provider"]) {
    detail = null;
    openSwipe = null;
    const k = kindOf.get(p.kind);
    if (k) openConnect(k);
  }

  async function load() {
    const [pk, p, a, c, s] = await Promise.all([
      api.GET("/api/provider-kinds", {}),
      api.GET("/api/providers", {}),
      api.GET("/api/accounts", {}),
      api.GET("/api/currencies", {}),
      api.GET("/api/settings", {}),
    ]);
    providerKinds = pk.data ?? [];
    providers = p.data ?? [];
    accounts = a.data ?? [];
    currencies = c.data ?? [];
    baseCurrency = s.data?.base_currency_code ?? "NZD";
    loading = false;
  }
  onMount(load);

  function openConnect(k: Schemas["ProviderKind"]) {
    error = null;
    notice = null;
    connectKind = k;
  }

  async function runSync(id: number) {
    openSwipe = null;
    syncing = id;
    error = null;
    notice = null;
    const { data, error: e } = await api.POST("/api/providers/{id}/sync", {
      params: { path: { id } },
      body: {},
    });
    if (e) error = apiErrorMessage(e, "Sync failed.");
    // Ahead of the cooldown check on purpose: a *replayed* disconnected run is still a
    // disconnected connection, and "already up to date" would be a comfortable lie about an
    // account that has stopped arriving at all.
    else if (data?.status === "disconnected") {
      // A 200 the user must not read as success. The server answers `Ok` deliberately — a
      // retired account is a state, not a failed request — so the wording has to carry the
      // difference the status code no longer does.
      error = data.detail ?? "This account is no longer connected upstream.";
    }
    // `fresh: false` means the cooldown was in force and this is the previous run coming back,
    // not a sync that just happened. Reporting its counts as new would claim an import that
    // did not occur — and the counts of a busy first sync would keep being re-announced on
    // every press.
    else if (data?.fresh === false)
      notice = `Already up to date — last synced ${formatDate(data.created_at)}. Not re-fetched.`;
    else if (data) notice = `Imported ${data.imported}, skipped ${data.skipped}.`;
    syncing = null;
    load();
  }

  /**
   * Sync every pollable connection, and keep going past the ones that cannot be.
   *
   * A household has several banks and they fail independently, so one dead connection must not
   * decide the fate of the run. This used to overwrite a single `error` per iteration and then
   * suppress the summary entirely if any of them had set it — so a run where three of four
   * connections imported normally reported one message about the fourth, and nothing at all
   * about the work that succeeded. Now every connection is counted and the summary always says
   * what happened to all of them.
   */
  async function syncAll() {
    syncingAll = true;
    error = null;
    notice = null;
    let imported = 0;
    let synced = 0;
    let skippedByCooldown = 0;
    const disconnected: string[] = [];
    const failed: string[] = [];


    for (const p of autoSyncable) {
      const { data, error: e } = await api.POST("/api/providers/{id}/sync", {
        params: { path: { id: p.id } },
        body: {},
      });
      // Same precedence as `runSync`, and for the same reason.
      if (e) failed.push(p.name);
      else if (data?.status === "disconnected") disconnected.push(p.name);
      else if (data?.fresh === false) skippedByCooldown += 1;
      else if (data) {
        synced += 1;
        imported += data.imported;
      }
    }

    // `synced` is counted from the runs that actually happened rather than derived by
    // subtracting from `autoSyncable.length`, now that a connection can leave the loop three
    // other ways: "Synced 3" must never mean "asked about 3 and contacted none".
    const plural = (n: number) => (n === 1 ? "" : "s");
    const upToDate = skippedByCooldown > 0 ? ` · ${skippedByCooldown} already up to date` : "";
    notice = `Synced ${synced} connection${plural(synced)} · ${imported} imported${upToDate}.`;
    // Both lists are named rather than counted: "1 disconnected" out of four connections sends
    // the user hunting for which one, and the badges below are the only other place it is said.
    const trouble = [
      disconnected.length > 0 ? `Disconnected: ${disconnected.join(", ")}.` : null,
      failed.length > 0 ? `Failed: ${failed.join(", ")}.` : null,
    ].filter(Boolean);
    if (trouble.length > 0) error = trouble.join(" ");


    syncingAll = false;
    load();
  }

  function askDelete(id: number) {
    openSwipe = null;
    detail = null;
    confirmDelete = id;
  }
  let delError = $state<string | null>(null);
  async function delProvider(id: number) {
    delError = null;
    delBusy = true;
    const { error: e } = await api.DELETE("/api/providers/{id}", { params: { path: { id } } });
    delBusy = false;
    if (e) {
      delError = apiErrorMessage(e, "Failed to remove connection.");
      return;
    }
    confirmDelete = null;
    load();
  }

  /** The line under a connection's name: what it feeds, and when it last did. */
  const feedsLine = (p: Schemas["Provider"]) =>
    `${providerLabel(p.kind)} · ${accountName.get(p.account_id) ?? "unknown account"}` +
    (p.last_synced_at ? ` · synced ${formatDate(p.last_synced_at)}` : "");
</script>

<div class="row spread wrap" style="margin-bottom:6px;gap:10px">
  <h1 style="font-size:20px">Bank sync</h1>
  <button class="btn btn-sm" onclick={syncAll} disabled={syncingAll || autoSyncable.length === 0}>
    {syncingAll ? "Syncing…" : "↻ Sync all"}
  </button>
</div>
<p class="muted small" style="margin:0 0 16px;max-width:64ch">
  Connect external data sources so transactions, balances and holdings flow into Sure. Feeds with
  account discovery sync on a schedule and on demand; a manual source has nothing to poll, so its
  rows come in through <a href="#/settings/import">Import</a> as a file.
</p>

{#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
{#if notice}<div class="badge" style="margin-bottom:12px">{notice}</div>{/if}

<!-- Above the list rather than only on the rows: the same notice the overview carries, so the
     two pages cannot end up describing the state differently. No `href` here — this *is* the
     page it would point at. -->
<StaleFeedNotice {providers} />

{#snippet providerAvatar(kind: string)}
  <span class="avatar square" style="background:{colorFor(kind)}">{providerInitials(kind)}</span>
{/snippet}

{#if loading}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{:else}
  <section class="card" style="margin-bottom:14px">
    <h2>Your connections · {providers.length}</h2>
    {#if providers.length === 0}
      <div class="empty">No connections yet — pick a source below to get started.</div>
    {:else}
      <div class="list-group">
        {#each providers as p (p.id)}
          {const k = $derived(kindOf.get(p.kind))}
          {const state = $derived(health(p))}
          <!-- `.conn` and the health class are what the suite finds a connection by. -->
          <div class="conn {state.tone}">
            <ListRow
              title={p.name}
              value={state.label}
              tone={state.tone}
              subtitle={state.detail ?? feedsLine(p)}
              onclick={() => ((openSwipe = null), (detail = p.id))}
              swipeOpen={openSwipe === p.id}
              onswipeopen={() => (openSwipe = p.id)}
              onswipeclose={() => {
                if (openSwipe === p.id) openSwipe = null;
              }}
              onswipefull={() => askDelete(p.id)}
            >
              {#snippet leading()}{@render providerAvatar(p.kind)}{/snippet}
              {#snippet actions()}
                {#if k?.accepts_payload}
                  <button
                    type="button"
                    class="sw-edit"
                    onclick={() => (location.hash = `#/settings/import?account=${p.account_id}`)}>Import</button
                  >
                {:else if state.tone === "bad"}
                  <button type="button" class="sw-edit" onclick={() => reconnect(p)}>Reconnect</button>
                {:else}
                  <button type="button" class="sw-edit" onclick={() => runSync(p.id)}>Sync</button>
                {/if}
                <button type="button" class="sw-del" onclick={() => askDelete(p.id)}>Remove</button>
              {/snippet}
            </ListRow>
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <section class="card">
    <h2>Add a connection</h2>
    {#if providerKinds.length === 0}
      <div class="empty">No providers available.</div>
    {:else}
      <div class="list-group">
        {#each providerKinds as k (k.kind)}
          <div class="cat-card">
            <ListRow
              title={providerLabel(k.kind)}
              subtitle={k.description}
              label={`${providerLabel(k.kind)}: ${k.supports_account_discovery ? "Find accounts" : "Add connection"}`}
              onclick={() => openConnect(k)}
            >
              {#snippet leading()}{@render providerAvatar(k.kind)}{/snippet}
            </ListRow>
          </div>
        {/each}
      </div>
    {/if}
  </section>
{/if}

<!-- A connection: its state in full, and everything you can do to it. -->
<Sheet open={detailProvider !== null} title={detailProvider?.name ?? ""} onclose={() => (detail = null)}>
  {#if detailProvider}
    {const p = $derived(detailProvider)}
    {const k = $derived(kindOf.get(p.kind))}
    {const state = $derived(health(p))}
    <div class="sheet-summary">
      {@render providerAvatar(p.kind)}
      <div class="big state {state.tone}">{state.label}</div>
      <div class="small muted">{feedsLine(p)}</div>
    </div>
    {#if state.detail}
      <!-- The server's own words. For a disconnection they are the only place the fix is spelled
           out; for a failing sync they are the upstream's message, which is what makes "sync
           failing" diagnosable instead of just alarming. -->
      <p class={["small detail", { bad: state.tone === "bad" }]}>{state.detail}</p>
    {/if}
    <ul class="menu-list">
      <li>
        {#if k?.accepts_payload}
          <!-- A manual source has nothing to poll, so its rows arrive as a file — which is the
               Import page's job, for every source at once. The link carries the connection's
               account so the upload lands where the connection points. -->
          <a href={`#/settings/import?account=${p.account_id}`} onclick={() => (detail = null)}>Import a file</a>
        {:else if state.tone === "bad"}
          <!-- No "Sync now" here: the account id this connection holds is gone upstream, so a
               sync can only fail again. The button that helps is the one that starts a fresh
               discovery. -->
          <button type="button" onclick={() => reconnect(p)}>Reconnect</button>
        {:else}
          <button type="button" onclick={() => runSync(p.id)} disabled={syncing === p.id}>
            {syncing === p.id ? "Syncing…" : "Sync now"}
          </button>
        {/if}
      </li>
    </ul>
    <ul class="menu-list">
      <li><button type="button" class="danger" onclick={() => askDelete(p.id)}>Remove connection</button></li>
    </ul>
  {/if}
</Sheet>

<DeleteSheet
  noun="connection"
  verb="Remove"
  name={deletingProvider?.name ?? null}
  note="The account and everything already imported into it stay. Nothing new arrives until you connect it again."
  error={delError}
  busy={delBusy}
  onconfirm={() => confirmDelete !== null && delProvider(confirmDelete)}
  onclose={() => ((confirmDelete = null), (delError = null))}
/>

{#if connectKind}
  <ProviderConnectModal
    kind={connectKind}
    {accounts}
    {currencies}
    {baseCurrency}
    onclose={() => (connectKind = null)}
    onchanged={(msg) => {
      notice = msg;
      load();
    }}
  />
{/if}

<style>
  .avatar.square {
    width: 32px;
    height: 32px;
    border-radius: 8px;
    font-weight: 700;
    letter-spacing: 0.02em;
  }
  .sheet-summary .avatar.square {
    width: 44px;
    height: 44px;
    border-radius: 11px;
    font-size: 15px;
    margin-bottom: 8px;
  }
  .state.ok {
    color: var(--positive);
  }
  .state.warn {
    color: var(--warn);
  }
  .state.bad {
    color: var(--negative);
  }
  .detail {
    margin: 0 4px 16px;
    color: var(--text-muted);
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .detail.bad {
    color: var(--negative);
  }
</style>
