<script lang="ts">
  // The one place import lives. Before this it lived in four: a button at the top of the accounts
  // page, two different row expanders, a paste box on the bank-sync page — and a fifth button on
  // the transactions page that pointed at the rules screen and had never imported anything.
  //
  // The page adds nothing to `ImportPanel` beyond a destination and an explanation. Accounts and
  // bank-sync link here; a row on the accounts page renders the same component, pre-scoped to
  // that account, so the two surfaces cannot drift.
  import ImportPanel from "../lib/ImportPanel.svelte";
  import { queryParams } from "../lib/router.svelte";
  import { refresh as refreshBalances } from "../lib/balances.svelte";
  import Sheet from "../lib/Sheet.svelte";
  import Icon from "../lib/Icon.svelte";

  // Where each kind of file comes from: one line per source, its steps a tap further in.
  const SOURCES = ["ASB", "myIR (student loan)", "Sharesies", "Anything else"] as const;
  type Source = (typeof SOURCES)[number];
  let guide = $state<Source | null>(null);

  // `?account=` pre-scopes the page, which is what a link from an account row or a bank-sync
  // connection carries. Absent, the upload is routed by what's in it.
  const scoped = $derived.by(() => {
    const raw = queryParams().get("account");
    const id = raw === null ? NaN : Number(raw);
    return Number.isFinite(id) ? id : undefined;
  });
</script>

<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <div>
    <h1 style="font-size:20px">Import</h1>
    <div class="muted small" style="max-width:70ch">
      Bank feeds only reach back about two years. Your bank's own export reaches much further, and
      for a student loan or a brokerage there is no feed of transactions at all — so this is how
      an account's history gets extended past what syncs on its own.
    </div>
  </div>
</div>

{#key scoped}
  <ImportPanel accountId={scoped} onchange={refreshBalances} />
{/key}

<h2 class="menu-caption" style="margin-top:20px">Where the files come from</h2>
<ul class="menu-list sources">
  {#each SOURCES as src (src)}
    <li>
      <button type="button" aria-haspopup="dialog" onclick={() => (guide = src)}>
        <span class="grow">{src}</span><Icon name="chevron-right" size={18} />
      </button>
    </li>
  {/each}
</ul>

<Sheet open={guide !== null} title={guide ?? ""} onclose={() => (guide = null)}>
  <div class="guide">
    {#if guide === "ASB"}
      <p>
        In FastNet, open the account → <strong>Export transactions</strong>, choose
        <strong>CSV</strong> and the <code>YYYY/MM/DD</code> date format, and pick as wide a date
        range as it allows.
      </p>
      <p>One file per account — select them all at once here.</p>
    {:else if guide === "myIR (student loan)"}
      <p>Export your <strong>TAP SLS Transactions</strong>.</p>
      <p>
        One export only reaches back about two years, so a whole loan takes several — pick them
        <em>together</em>, because the checks that catch a missing window can only run with every
        export in hand.
      </p>
    {:else if guide === "Sharesies"}
      <p>Request an export from your account settings and drop the <code>.zip</code> in whole.</p>
    {:else if guide === "Anything else"}
      <p>A <code>.csv</code> with <code>date</code> and <code>amount</code> columns.</p>
      <p>
        <code>description</code>, <code>merchant</code>, <code>currency</code> and
        <code>external_id</code> are used if they're there.
      </p>
    {/if}
  </div>
</Sheet>

<style>
  .sources {
    max-width: 640px;
  }
  .guide p {
    margin: 0 4px 12px;
    font-size: 15px;
    line-height: 1.55;
  }
  code {
    /* Not --surface-2: it is the same colour as a sheet's --bg-elev, so it would vanish. */
    background: color-mix(in srgb, var(--text) 8%, transparent);
    border-radius: 4px;
    padding: 0 4px;
  }
</style>
