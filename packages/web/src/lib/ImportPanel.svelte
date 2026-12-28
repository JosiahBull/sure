<script lang="ts">
  // The one import surface. Every file that comes into Sure comes through here.
  //
  // It replaces four panels that each did a bit of this — a multi-account ASB upload, a
  // per-account ASB import, a myIR upload, a Sharesies zip — and disagreed on everything a
  // person would expect to be the same: two of them previewed, one could be undone, each took a
  // different set of extensions, and three promised drag-and-drop that none of them implemented.
  //
  // Two steps on purpose. Picking files previews them — what the file is, how many rows, where
  // each is going, whether the balances agree — and only then does a second request commit. The
  // preview runs the same code path as the commit up to one branch, so it can't describe an
  // import that wouldn't happen, and the commit sends every assignment back explicitly, so what
  // was on screen is exactly what runs.
  import { onMount } from "svelte";
  import { api, formatDate, formatMoney, type Schemas } from "./api";
  import DeleteSheet from "./DeleteSheet.svelte";
  import ListRow from "./ListRow.svelte";
  import Sheet from "./Sheet.svelte";
  import { mutating } from "./lastKnown";
  import { ensureLoaded as ensurePeople, ownershipLabel } from "./people.svelte";
  import { oversized, uploadBody } from "./zip";

  let {
    accountId,
    currency = "NZD",
    onchange,
  }: { accountId?: number; currency?: string; onchange?: () => void } = $props();

  type Result = Schemas["ImportResult"];
  type Item = Schemas["ImportItem"];
  type Source = Schemas["ImportSource"];

  /** Why the server thinks an item belongs to an account, in words. */
  const MATCH_LABEL: Record<string, string> = {
    assigned: "you chose it",
    previous_import: "imported here before",
    account_number: "matches the stored account number",
    account_name: "the number appears in the account name",
    only_candidate: "the only account this can go to",
    account_owner: "the export names its owner",
    transaction_history: "its transactions match this account's",
  };

  const SOURCE_LABEL: Record<Source, string> = {
    asb_csv: "ASB transaction export",
    myir_sls: "myIR student-loan export",
    sharesies_zip: "Sharesies export",
    csv_upload: "transaction CSV",
  };
  /** The same, where the account is already named beside it. */
  const SOURCE_SHORT: Record<Source, string> = {
    asb_csv: "ASB",
    myir_sls: "myIR",
    sharesies_zip: "Sharesies",
    csv_upload: "CSV",
  };

  let busy = $state<null | "preview" | "refresh" | "import" | "undo" | "sync">(null);
  let error = $state<string | null>(null);
  let preview = $state<Result | null>(null);
  let done = $state<Result | null>(null);
  let pending = $state<File[]>([]);
  let fileInput = $state<HTMLInputElement | null>(null);
  let dragging = $state(false);
  /**
   * Chosen account per source account, keyed so a re-render can't lose it.
   *
   * Three states, and the third is not a spelling of the second. `null` is *undecided* — nothing
   * matched and nobody has said what to do — and is sent as no assignment at all, leaving the
   * server's evidence tiers to answer. `"skip"` is a decision, and is sent as one: omitting it
   * would let those same tiers place the file anyway, which is exactly what "skip this one" used
   * to do.
   */
  let chosen = $state<Record<string, number | "skip" | null>>({});
  /**
   * The date a pending feed owns from, per source account, where the person importing has stated
   * one. The third way out of an `unsynced_feed` block — see the row's own explanation.
   */
  let statedCutover = $state<Record<string, string>>({});
  let accounts = $state<Schemas["Account"][]>([]);
  // On by default, matching the endpoint: without it an imported history starts from nothing,
  // because an account reads as 0 before its earliest transaction.
  let openingBalance = $state(true);
  /** Set only after a failed detect, so the person can say what the file is. */
  let sourceOverride = $state<Source | "">("");
  let history = $state<Schemas["ImportRecord"][]>([]);
  /** The history row whose sheet is open. */
  let selected = $state<Schemas["ImportRecord"] | null>(null);
  /** The undo being confirmed: one source's rows in one account. */
  let confirmUndo = $state<{ account: number; source: Source } | null>(null);
  let undoError = $state<string | null>(null);
  let notice = $state<string | null>(null);
  /** What an undo couldn't take back — a backfilled valuation series outlives its holdings. */
  let undoWarnings = $state<string[]>([]);

  async function load() {
    const [a, h] = await Promise.all([
      api.GET("/api/accounts", {}),
      api.GET("/api/imports", {
        params: { query: accountId === undefined ? {} : { account_id: accountId } },
      }),
      // Needed before the targets are drawn: two people's student loans are routinely both
      // called "Student loan", and without the owner beside it the picker offers two
      // identical options.
      ensurePeople(),
    ]);
    accounts = (a.data ?? []).filter((x) => !x.archived);
    history = h.data ?? [];
  }
  onMount(load);

  /**
   * A binary upload doesn't fit the JSON client (openapi-fetch serialises bodies), so post the
   * bytes straight to the same-origin API — dev proxies `/api` to the backend.
   */
  async function post(files: File[], dryRun: boolean, assign?: string, cutover?: string) {
    const built = await uploadBody(files);
    if ("error" in built) throw new Error(built.error);

    const params = new URLSearchParams({
      dry_run: String(dryRun),
      opening_balance: String(openingBalance),
    });
    if (assign) params.set("assign", assign);
    if (cutover) params.set("cutover", cutover);
    if (sourceOverride) params.set("source", sourceOverride);
    // Bracketed by hand: the one write that does not go through the shared client's verbs.
    const res = await mutating(() =>
      fetch(`/api/import?${params}`, {
        method: "POST",
        headers: { "Content-Type": built.contentType },
        body: built.body,
      }),
    );
    if (!res.ok) {
      const body = await res.json().catch(() => null);
      throw new Error(body?.error?.message ?? "Import failed.");
    }
    return (await res.json()) as Result;
  }

  async function choose(files: File[]) {
    if (files.length === 0) return;
    // Refused before anything is read or sent: see `MAX_UPLOAD_BYTES`. Nothing is held in
    // `pending` either, so the source picker below stays hidden: what the file is was never the
    // question.
    const refusal = oversized(files);
    if (refusal) {
      error = refusal;
      done = null;
      preview = null;
      pending = [];
      if (fileInput) fileInput.value = "";
      return;
    }
    busy = "preview";
    error = null;
    done = null;
    preview = null;
    // Held before the request, not after it succeeds: a failed *detect* is the case where the
    // source picker below offers a retry, and it has to have the same files to retry with.
    pending = files;
    try {
      await load();
      const result = await post(files, true);
      // Pre-scoped to one account: the row this panel sits in *is* the answer, whatever the
      // routing tiers worked out — which is what the old per-account endpoints did by having
      // the account in their path.
      chosen = Object.fromEntries(
        result.items.map((x) => [x.source_account, accountId ?? x.account_id ?? null]),
      );
      preview = result;
      // Pre-scoped, so the account was decided by where this panel is rather than by the routing
      // tiers — and the row count depends on *that* account's cutover, so it has to be re-asked.
      if (accountId !== undefined) await refresh();
    } catch (e) {
      error = e instanceof Error ? e.message : "Could not read that file.";
    }
    if (fileInput) fileInput.value = ""; // so re-picking the same file fires `change` again
    busy = null;
  }

  /**
   * Re-run the preview against the assignments now on screen.
   *
   * Not cosmetic: how many rows an item contributes depends on the *target account's* cutover,
   * so until an account is chosen the count can only be "all of them". Picking one can only
   * reduce it. Re-asking keeps the number on the button equal to the number the commit will
   * import, which is the whole point of previewing.
   */
  async function refresh() {
    if (pending.length === 0 || busy === "refresh" || busy === "import") return;
    busy = "refresh";
    try {
      preview = await post(pending, true, assignments, cutovers);
    } catch (e) {
      error = e instanceof Error ? e.message : "Could not re-read that file.";
    }
    busy = null;
  }

  async function commit() {
    if (pending.length === 0) return;
    busy = "import";
    error = null;
    try {
      done = await post(pending, false, assignments, cutovers);
      cancel();
      await load();
      onchange?.();
    } catch (e) {
      error = e instanceof Error ? e.message : "Import failed.";
    }
    busy = null;
  }

  /**
   * Sync a feed that is holding one file up, then re-preview.
   *
   * The recommended way out of an `unsynced_feed` block, and the reason the block carries its
   * feeds by id: the advice used to be "sync it, then import again", which meant leaving this
   * screen, finding the connection, syncing it, and picking the files a second time. A failed
   * sync is reported and changes nothing — the block simply stands.
   */
  async function syncFeed(providerId: number) {
    busy = "sync";
    error = null;
    notice = null;
    const { error: e } = await api.POST("/api/providers/{id}/sync", {
      params: { path: { id: providerId } },
      body: {},
    });
    busy = null;
    if (e) {
      error =
        (e as { error?: { message?: string } })?.error?.message ??
        "That feed could not be synced, so it still owns a period this import can't see.";
      return;
    }
    notice = "Synced. Re-reading the files against what it posted…";
    await refresh();
    // Only meaningful until the next thing happens, and the refreshed table says the rest.
    notice = null;
  }

  function cancel() {
    preview = null;
    pending = [];
    sourceOverride = "";
    statedCutover = {};
  }

  async function undo(target: { account: number; source: Source }) {
    busy = "undo";
    undoError = null;
    notice = null;
    undoWarnings = [];
    const { data, error: e } = await api.DELETE("/api/import/{account_id}/{source}", {
      params: { path: { account_id: target.account, source: target.source } },
    });
    busy = null;
    if (e) {
      // Said in the confirmation it failed in, which stays open: the panel's banner is behind it.
      undoError = (e as { error?: { message?: string } })?.error?.message ?? "Could not undo.";
      return;
    }
    if (data) {
      const extras = data.extras
        .filter((x) => x.skipped > 0)
        .map((x) => `${x.skipped} ${x.kind}`);
      const also = extras.length ? `, and ${extras.join(" and ")}` : "";
      // Names the figure, because "removed" with no number can't be told from "did nothing" —
      // and a second Remove on the same source legitimately deletes 0.
      notice = data.deleted || extras.length
        ? `Removed ${data.deleted} transaction${data.deleted === 1 ? "" : "s"}${also}.`
        : "Nothing to remove — that importer's rows are already gone.";
      undoWarnings = data.warnings;
    }
    confirmUndo = null;
    selected = null;
    await load();
    onchange?.();
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    choose([...(e.dataTransfer?.files ?? [])]);
  }

  /**
   * Every assignment on screen, so the commit can't drift from the preview — `skip` included,
   * because that is a decision the server has to be told. Only *undecided* rows are left out.
   */
  const assignments = $derived(
    Object.entries(chosen)
      .filter(([, id]) => id !== null)
      .map(([source, id]) => `${source}:${id}`)
      .join(","),
  );
  /**
   * Every stated cutover, for the rows whose feed hasn't posted yet. Sent on the preview too, so
   * the row count on the button is the count a date actually produces rather than a promise.
   */
  const cutovers = $derived(
    Object.entries(statedCutover)
      .filter(([, date]) => date)
      .map(([source, date]) => `${source}:${date}`)
      .join(","),
  );
  /**
   * Items that will actually import: an account chosen, and no unresolved block standing in the
   * way. A blocked one is deliberately not counted — the button would otherwise promise "into 2
   * accounts" while one of them takes nothing.
   */
  const ready = $derived(
    (preview?.items ?? []).filter(
      (x) => typeof chosen[x.source_account] === "number" && !x.blocked,
    ).length,
  );
  const rowsFor = (x: Item) =>
    typeof chosen[x.source_account] === "number" ? x.would_import : 0;
  /** The items whose target account has a conflict, still unresolved on the last preview. */
  const blocked = $derived(
    (preview?.items ?? []).filter(
      (x) => x.blocked && typeof chosen[x.source_account] === "number",
    ),
  );
  const totalRows = $derived((preview?.items ?? []).reduce((n, x) => n + rowsFor(x), 0));
  /** Only worth asking about when a source in this upload can actually offer one. */
  const offersOpening = $derived(
    (preview?.items ?? []).some((x) => x.reconciliation?.implied_opening_minor != null),
  );
  const count = (n: number, noun: string) =>
    `${n.toLocaleString("en-NZ")} ${noun}${n === 1 ? "" : "s"}`;
  const monthOf = (iso: string) =>
    new Date(`${iso.slice(0, 10)}T00:00:00`).toLocaleDateString("en-NZ", {
      month: "short",
      year: "numeric",
    });
  /** A label as a heading. Not a blanket capitalise: that would turn "myIR" into "MyIR". */
  const sheetTitle = (source: Source) =>
    source === "csv_upload" ? "Transaction CSV" : SOURCE_LABEL[source];
  /** A history row's second line: where it came from (unless that is its title) and its span. */
  const historyLine = (h: Schemas["ImportRecord"]) => {
    const span =
      h.covered_from && h.covered_to ? `${monthOf(h.covered_from)} – ${monthOf(h.covered_to)}` : "";
    return accountId === undefined ? [SOURCE_SHORT[h.source], span].filter(Boolean).join(" · ") : span;
  };

  const money = (minor: number | null | undefined, ccy: string) =>
    minor === null || minor === undefined ? "—" : formatMoney(minor, ccy);
  const currencyOf = (id: number | "skip" | null) =>
    accounts.find((a) => a.id === id)?.currency_code ?? currency;
  /**
   * The default date to offer for a pending feed: today. The file's history is the past, and a
   * feed nobody has synced yet has posted nothing — so "it owns from today" imports everything
   * on hand and leaves the future to it. It is only a default; the input is there because the
   * person may know better, and the row says what the risk is if they don't.
   */
  const today = () => new Date().toISOString().slice(0, 10);
  const nameOf = (id: number) => accounts.find((a) => a.id === id)?.name ?? `account ${id}`;
  /** The accounts a source can legitimately go to, so the picker can't offer a wrong one. */
  const targetsFor = (source: Source) =>
    accounts.filter((a) => ACCEPTS[source](a.kind));
  /**
   * An account as the picker names it. The owner is always appended, not just when two names
   * collide: a household's two student loans are both "Student loan", and a label that only
   * disambiguates *sometimes* is one you can't trust the rest of the time.
   */
  const optionLabel = (a: Schemas["Account"]) => `${a.name} · ${ownershipLabel(a.ownership)}`;
  /** The full label of what's currently picked — the closed `<select>` truncates it. */
  const chosenLabel = (sourceAccount: string) => {
    const id = chosen[sourceAccount];
    if (typeof id !== "number") return undefined;
    const account = accounts.find((a) => a.id === id);
    return account && optionLabel(account);
  };
  const BANK_KINDS = ["cash", "bank", "savings", "credit_card", "revolving_credit"];
  const ACCEPTS: Record<Source, (kind: string) => boolean> = {
    asb_csv: (k) => BANK_KINDS.includes(k),
    myir_sls: (k) => k === "student_loan",
    sharesies_zip: (k) => k === "brokerage",
    csv_upload: () => true,
  };
</script>

<div class={["import", { framed: preview || done }]}>
  {#if error}
    <div class="error-banner" style="margin-bottom:10px">{error}</div>
    <!-- A file the sniff couldn't place is the one error worth offering a next step for: the
         upload is probably fine and only its kind is in question. Only with files in hand to
         retry with, so not after an undo, or an upload refused for its size. -->
    {#if pending.length}
      <div class="row wrap" style="gap:8px;align-items:center;margin-bottom:10px">
        <span class="small faint">Not what you expected? Say what the file is:</span>
        <select class="select" bind:value={sourceOverride} onchange={() => choose(pending)}>
          <option value="">Work it out from the file</option>
          {#each Object.entries(SOURCE_LABEL) as [value, label]}
            <option {value}>{label}</option>
          {/each}
        </select>
      </div>
    {/if}
  {/if}
  {#if notice}<div class="ok-banner">{notice}</div>{/if}
  {#each undoWarnings as w}<div class="warn-banner">{w}</div>{/each}

  {#if done}
    {const imported = $derived(done.items.reduce((n, x) => n + x.imported, 0))}
    {const into = $derived(done.items.filter((x) => x.imported > 0).length)}
    <div class="ok-banner">
      {#if imported}
        Imported {count(imported, "transaction")}{into > 1 ? ` into ${into} accounts` : ""}.
        They're uncategorised: <a href="#/settings/rules">run your rules</a> to sort them.
      {:else}
        Nothing new: every row in this {SOURCE_LABEL[done.source]} was already here.
      {/if}
    </div>
    {#each done.warnings as w}<div class="warn-banner">{w}</div>{/each}
    <ul class="items">
      {#each done.items as x}
        <li class="item">
          <div class="item-head">
            <span class="item-title">{x.account_name ?? "Not imported"}</span>
            <span class="item-count tabular">{count(x.imported, "new row")}</span>
          </div>
          <div class="item-sub">
            <span class="mono">{x.source_account}</span>{#if x.skipped}{" · "}{x.skipped.toLocaleString(
                "en-NZ",
              )} already here{/if}{#if x.held_back}{" · "}{x.held_back.toLocaleString("en-NZ")} held
              back{/if}
          </div>
          <!-- Named here too, because the commit no longer stops for it: the reader needs to see
               which file is still waiting once the rest have landed. -->
          {#if x.blocked}<div class="small warn-text">Still held up: {x.blocked.message}</div>{/if}
          {#if !x.blocked}
            {#each x.warnings as w}<div class="item-warn">{w}</div>{/each}
          {/if}
        </li>
      {/each}
    </ul>
    <div class="actions">
      <button class="btn btn-sm" onclick={() => (done = null)}>Done</button>
    </div>
  {:else if preview}
    <div class="preview-head">
      <div style="font-weight:600">
        {SOURCE_LABEL[preview.source]} · {count(preview.items.length, "account")}
      </div>
      <div class="small faint">Check where each one goes. Nothing is saved until you import.</div>
    </div>
    {#each preview.warnings as w}<div class="warn-banner">{w}</div>{/each}

    <ul class="items">
      {#each preview.items as x}
        {const ccy = $derived(currencyOf(chosen[x.source_account]))}
        {const target = $derived(chosen[x.source_account])}
        {const held = $derived(x.blocked && typeof target === "number")}
        <li class="item">
          <div class="item-head">
            <span class="item-title">{x.label ?? x.source_account}</span>
            <span class={["item-count tabular", { faint: busy === "refresh" }]}>
              {count(rowsFor(x), "row")}
            </span>
          </div>
          <div class="item-sub">
            {#if x.label}<span class="mono">{x.source_account}</span>{" · "}{/if}{#if x.covered_from && x.covered_to}{formatDate(x.covered_from)} – {formatDate(x.covered_to)}{/if}
          </div>
          {#if x.sources.length}
            <div class="item-sub ell" title={x.sources.join(", ")}>{x.sources.join(", ")}</div>
          {/if}

          <label class="item-field">
            <span class="small faint">Import into</span>
            <select
              class="select"
              bind:value={chosen[x.source_account]}
              onchange={refresh}
              disabled={busy !== null || accountId !== undefined}
              title={chosenLabel(x.source_account)}
            >
              <!-- `null` is undecided and stays unlabelled; "skip" is a choice, and is one the
                   server is told about so its evidence tiers don't place the file anyway. The two
                   used to be the same value, which is why skipping a row zeroed it on screen and
                   imported it regardless. -->
              {#if target === null}
                <option value={null}>Choose an account</option>
              {/if}
              <option value="skip">Skip this one</option>
              {#each targetsFor(preview.source) as a}
                <option value={a.id}>{optionLabel(a)}</option>
              {/each}
            </select>
          </label>
          {#if x.matched_by && target === x.account_id}
            <div class="small faint">Matched: {MATCH_LABEL[x.matched_by] ?? x.matched_by}</div>
          {:else if !x.matched_by && target === null}
            <div class="small warn-text">Nothing matched. Choose an account.</div>
          {:else if target === "skip"}
            <div class="small faint">Skipped</div>
          {/if}

          {#if x.reconciliation && !held && target !== "skip"}
            {const r = $derived(x.reconciliation)}
            <div class="small faint tabular">
              <!-- A mismatch is not restated here: the server's warning below names both figures
                   and says what to check. -->
              Closes at {money(r.ledger_balance_minor, ccy)}{#if r.account_balance_minor === r.ledger_balance_minor},
                <span class="pos">matches this account</span>{/if}{#if r.opening_balance_minor !== null}.
                Opens at {money(r.opening_balance_minor, ccy)}{#if r.opening_balance_as_of}
                  on {formatDate(r.opening_balance_as_of)}{/if}{/if}
            </div>
          {/if}
          {#if x.held_back > 0}
            <div class="small faint">
              {x.held_back} held back{x.cutover ? ` from ${formatDate(x.cutover)}` : ""}: a bank feed
              already covers them
            </div>
          {/if}
          {#each x.extras as extra}
            <div class="small faint">Also {extra.imported || extra.skipped} {extra.kind}</div>
          {/each}

          <!-- The conflict, and every way out of it, in the file it belongs to. This used to be a
               422 that took the whole upload with it: no list, no picker, and the only advice
               ("sync it, then import again") pointing at another screen. -->
          {#if held && x.blocked}
            {const block = $derived(x.blocked)}
            <div class="blocked">
              <div class="small"><strong>Held up.</strong> {block.message}</div>
              <div class="row wrap" style="gap:6px;align-items:center;margin-top:6px">
                <!-- Only where the picker above can undo it. Pre-scoped to one account the picker
                     is disabled, so a skip would be a one-way door, and there "import nothing of
                     the only file" is what Cancel already does. -->
                {#if accountId === undefined}
                  <button
                    class="btn btn-sm"
                    onclick={() => {
                      chosen[x.source_account] = "skip";
                      refresh();
                    }}
                    disabled={busy !== null}
                  >
                    Skip this file
                  </button>
                {/if}
                {#each block.feeds as feed}
                  <button
                    class="btn btn-sm"
                    onclick={() => syncFeed(feed.provider_id)}
                    disabled={busy !== null}
                  >
                    {busy === "sync" ? "Syncing…" : `Sync ${feed.name}`}
                  </button>
                {/each}
                {#if block.reason === "unsynced_feed"}
                  <label class="small faint" style="display:flex;gap:4px;align-items:center">
                    or it owns from
                    <input
                      class="input"
                      type="date"
                      style="width:15ch"
                      value={statedCutover[x.source_account] ?? today()}
                      onchange={(e) => {
                        statedCutover[x.source_account] = (e.currentTarget as HTMLInputElement).value;
                        refresh();
                      }}
                      disabled={busy !== null}
                    />
                  </label>
                {/if}
              </div>
            </div>
          {/if}

          <!-- Only for a file that is going somewhere: a skipped one has nothing to warn about,
               and a held one's conflict is stated just above, beside what resolves it. -->
          {#if typeof target === "number" && !x.blocked}
            {#each x.warnings as w}<div class="item-warn">{w}</div>{/each}
          {/if}
        </li>
      {/each}
    </ul>

    {#if offersOpening}
      <label class="opening small">
        <input type="checkbox" bind:checked={openingBalance} onchange={refresh} disabled={busy !== null} />
        <span>
          Record opening balances, so each history starts from what the account held rather than
          from zero.
        </span>
      </label>
    {/if}
    <!-- Said before the button, not after the import: one unresolved file no longer stops the
         others, and the reader should know that is what they are about to do. -->
    {#if blocked.length && ready > 0}
      <div class="small warn-text" style="margin-top:10px">
        {`${blocked.length === 1 ? "One file is" : `${blocked.length} files are`} held up and won't be imported. The rest will.`}
      </div>
    {/if}
    <div class="actions">
      <button class="btn btn-sm" onclick={cancel} disabled={busy !== null}>Cancel</button>
      <button class="btn btn-sm btn-primary" onclick={commit} disabled={busy !== null || ready === 0}>
        {busy === "import"
          ? "Importing…"
          : busy === "refresh"
            ? "Recounting…"
            : `Import ${totalRows}${accountId === undefined ? ` into ${count(ready, "account")}` : ""}`}
      </button>
    </div>
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class={["drop", { dragging }]}
      ondragover={(e) => {
        e.preventDefault();
        dragging = true;
      }}
      ondragleave={() => (dragging = false)}
      ondrop={onDrop}
    >
      <!-- Two ways in, one per kind of device. A phone cannot drop a file, so there the
           sentence would describe a gesture that does not exist, and its inline link is too
           small to hit: a touch screen gets a thumb-sized button instead. -->
      <p class="drop-lead pointer-only">
        Drop your exports here, or
        <button class="link" onclick={() => fileInput?.click()} disabled={busy !== null}>
          {busy === "preview" ? "reading…" : "choose files"}</button
        >
      </p>
      <button
        type="button"
        class="btn btn-primary choose-btn"
        onclick={() => fileInput?.click()}
        disabled={busy !== null}
      >
        {busy === "preview" ? "Reading…" : "Choose files"}
      </button>
      <p class="small faint drop-hint">
        ASB .csv, myIR .xlsx or Sharesies .zip exports, several at once if you like. Rows already
        here are skipped.
      </p>
      <input
        bind:this={fileInput}
        type="file"
        multiple
        accept=".csv,.xlsx,.zip,text/csv,application/zip,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        style="display:none"
        onchange={(e) => choose([...((e.currentTarget as HTMLInputElement).files ?? [])])}
      />
    </div>

  {/if}
</div>

<!-- "Import history", not "Imported here": it is a log of what was done, and an undo can empty
     the account without changing a word of it. Hidden while a preview or result is on screen,
     which is what the panel above is about at that point. -->
{#if history.length && !preview && !done}
  <h2 class="menu-caption history-caption">Import history</h2>
  <div class="list-group inset">
    {#each history as h (h.id)}
      <ListRow
        title={accountId === undefined ? nameOf(h.account_id) : SOURCE_LABEL[h.source]}
        value={count(h.imported, "row")}
        subtitle={historyLine(h)}
        flag={formatDate(h.created_at)}
        onclick={() => (selected = h)}
      />
    {/each}
  </div>
{/if}

<Sheet
  open={selected !== null}
  title={selected ? sheetTitle(selected.source) : ""}
  onclose={() => (selected = null)}
>
  {#if selected}
    {const h = $derived(selected)}
    <ul class="menu-list">
      <li>
        <div class="menu-row"><span>Account</span><span class="menu-detail">{nameOf(h.account_id)}</span></div>
      </li>
      <!-- A plain CSV has no account of its own to name: the server records it as "csv". -->
      {#if h.source_account && h.source !== "csv_upload"}
        <li>
          <div class="menu-row">
            <span>From</span><span class="menu-detail mono">{h.source_account}</span>
          </div>
        </li>
      {/if}
      <li>
        <div class="menu-row">
          <span>Imported</span><span class="menu-detail">{formatDate(h.created_at)}</span>
        </div>
      </li>
      {#if h.covered_from && h.covered_to}
        <li>
          <div class="menu-row">
            <span>Covering</span>
            <span class="menu-detail">{formatDate(h.covered_from)} – {formatDate(h.covered_to)}</span>
          </div>
        </li>
      {/if}
    </ul>
    <ul class="menu-list">
      <li>
        <div class="menu-row"><span>New rows</span><span class="menu-detail tabular">{h.imported.toLocaleString("en-NZ")}</span></div>
      </li>
      <li>
        <div class="menu-row"><span>Already here</span><span class="menu-detail tabular">{h.skipped.toLocaleString("en-NZ")}</span></div>
      </li>
      {#if h.held_back > 0}
        <li>
          <div class="menu-row">
            <span>Held back</span>
            <span class="menu-detail tabular">{h.held_back.toLocaleString("en-NZ")}</span>
          </div>
        </li>
      {/if}
    </ul>
    {#if h.held_back > 0}
      <p class="menu-note">
        Held back: dates a bank feed already covers{h.cutover ? `, from ${formatDate(h.cutover)}` : ""},
        so nothing is counted twice.
      </p>
    {/if}
    {#if h.filenames.length}
      <h3 class="menu-caption">{h.filenames.length === 1 ? "File" : "Files"}</h3>
      <ul class="menu-list">
        {#each h.filenames as name}
          <li><div class="menu-row"><span class="file-name">{name}</span></div></li>
        {/each}
      </ul>
    {/if}
  {/if}
  {#snippet footer()}
    {#if selected}
      {const h = $derived(selected)}
      <button
        type="button"
        class="btn btn-danger btn-block"
        disabled={busy !== null}
        onclick={() => {
          undoError = null;
          confirmUndo = { account: h.account_id, source: h.source };
        }}
      >
        Remove all {SOURCE_SHORT[h.source]} rows from {nameOf(h.account_id)}…
      </button>
    {/if}
  {/snippet}
</Sheet>

<!-- One undo per *source*, not per upload: overlapping uploads share their content-derived ids,
     so a later upload's rows were skipped rather than written and there is nothing of it on its
     own to take back. The note says so before the button, not after. -->
<DeleteSheet
  noun="imported rows"
  verb="Remove"
  name={confirmUndo
    ? `Every ${SOURCE_LABEL[confirmUndo.source]} row in ${nameOf(confirmUndo.account)}`
    : null}
  note="Your bank feed's rows and anything entered by hand stay. Overlapping uploads share their rows, so this takes back every import from this source, not just this one."
  error={undoError}
  busy={busy === "undo"}
  onconfirm={() => confirmUndo && undo(confirmUndo)}
  onclose={() => (confirmUndo = null)}
/>

<style>
  .import {
    margin: 2px 0 12px;
  }
  /* Framed only while it holds a preview or a result. Idle, the drop target is the only thing in
     it and draws its own border. */
  .import.framed {
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: var(--r);
    padding: 12px;
  }
  .preview-head {
    margin-bottom: 10px;
  }
  /* One card per file: on a phone a table of five columns squeezed the picker to one letter. */
  .items {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .item {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px;
    border: 1px solid var(--border);
    border-radius: var(--r);
    background: var(--surface);
    min-width: 0;
  }
  .item-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }
  .item-title {
    min-width: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .item-count {
    flex: none;
    font-weight: 600;
  }
  .item-sub {
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .item-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 6px;
  }
  .item-field :global(.select) {
    width: 100%;
  }
  .item-warn {
    font-size: 12.5px;
    color: var(--warn);
    line-height: 1.45;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 12px;
  }
  .ok-banner a {
    color: inherit;
  }
  /* The drop target has to look like one before anything is dragged over it, or nobody tries. */
  .drop {
    border: 1px dashed var(--border);
    border-radius: var(--r);
    padding: 18px 14px;
    text-align: center;
    transition: background 120ms ease, border-color 120ms ease;
  }
  .drop.dragging {
    border-color: var(--accent, var(--positive));
    background: color-mix(in srgb, var(--positive) 8%, transparent);
  }
  .link {
    background: none;
    border: 0;
    padding: 0;
    font: inherit;
    color: var(--text);
    text-decoration: underline;
    cursor: pointer;
  }
  .ok-banner,
  .warn-banner {
    padding: 8px 12px;
    border-radius: var(--r);
    font-size: 13px;
    margin-bottom: 10px;
  }
  .ok-banner {
    background: color-mix(in srgb, var(--positive) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--positive) 38%, transparent);
    color: var(--positive);
  }
  .warn-banner {
    background: color-mix(in srgb, var(--warn) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--warn) 38%, transparent);
    color: var(--warn);
  }
  .warn-text {
    color: var(--warn);
  }
  /* Inside the row it belongs to, and wide enough to read: the whole point is that one file's
     conflict is one file's problem, so it must not look like a page-level failure. */
  .blocked {
    margin-top: 6px;
    padding: 8px;
    border: 1px solid color-mix(in srgb, var(--warn) 38%, transparent);
    background: color-mix(in srgb, var(--warn) 8%, transparent);
    border-radius: var(--r);
  }
  .opening {
    margin-top: 12px;
    display: flex;
    gap: 6px;
    align-items: baseline;
    max-width: 58ch;
    cursor: pointer;
    color: var(--text-faint);
  }
  .history-caption {
    margin-top: 18px;
  }
  .file-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 14px;
  }
  .drop-lead {
    margin: 0 0 6px;
    font-size: 15px;
  }
  .drop-hint {
    max-width: 60ch;
    margin: 0 auto;
    line-height: 1.5;
  }
  /* Pointer devices get the drag-and-drop sentence and its inline link; a touch screen, which
     has neither a drag nor a 20px-accurate tap, gets the button. */
  .choose-btn {
    display: none;
  }
  @media (pointer: coarse) {
    .pointer-only {
      display: none;
    }
    .choose-btn {
      display: inline-flex;
      margin-bottom: 12px;
    }
  }
</style>
