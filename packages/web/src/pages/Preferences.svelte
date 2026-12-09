<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Schemas } from "../lib/api";
  import { refreshSettings } from "../lib/settings.svelte";
  import Icon from "../lib/Icon.svelte";
  import Sheet from "../lib/Sheet.svelte";

  type McpMode = Schemas["McpMode"];

  let currencies = $state<Schemas["Currency"][]>([]);
  let settings = $state<Schemas["SettingsView"] | null>(null);
  let notice = $state<string | null>(null);
  let error = $state<string | null>(null);
  let importText = $state("");
  let showRestore = $state(false);

  async function load() {
    const [c, s] = await Promise.all([api.GET("/api/currencies", {}), api.GET("/api/settings", {})]);
    currencies = c.data ?? [];
    settings = s.data ?? null;
  }
  onMount(load);

  async function setBase(code: string) {
    await api.PUT("/api/settings", { body: { base_currency_code: code } });
    notice = "Base currency updated.";
    // Republish it, or every figure elsewhere in the app keeps labelling itself against the old
    // base until the next page load — the new base reading "USD 12.00" on its own screens.
    await refreshSettings();
    load();
  }

  // What the environment permits, and therefore which options this page may offer. `off`
  // (the default, `SURE_MCP` unset) means the endpoint is not mounted at all and the control
  // below is disabled — showing an enabled control that silently does nothing would be worse
  // than showing a disabled one that says why.
  const MCP_LABELS: Record<McpMode, string> = {
    off: "Off",
    read: "Read only",
    write: "Read and write",
  };
  const MCP_ORDER: McpMode[] = ["off", "read", "write"];
  const mcpAllowed = $derived(
    MCP_ORDER.slice(0, MCP_ORDER.indexOf(settings?.mcp_ceiling ?? "off") + 1),
  );
  const mcpLocked = $derived((settings?.mcp_ceiling ?? "off") === "off");

  async function setMcpMode(mode: McpMode) {
    error = null;
    const { error: e } = await api.PUT("/api/settings", {
      body: {
        base_currency_code: settings?.base_currency_code ?? "NZD",
        mcp_mode: mode,
      },
    });
    if (e) {
      error = "Could not change agent access — the server refused it.";
      return;
    }
    notice =
      mode === "off"
        ? "Agent access turned off."
        : `Agent access set to ${MCP_LABELS[mode].toLowerCase()}.`;
    load();
  }

  async function exportConfig() {
    const { data } = await api.GET("/api/config/export", {});
    if (!data) return;
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `sure-config-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    notice = "Config exported.";
  }
  async function importConfig() {
    error = null;
    let parsed: unknown;
    try {
      parsed = JSON.parse(importText);
    } catch {
      error = "That isn't valid JSON.";
      return;
    }
    // The snapshot body is an opaque JSON blob (serde_json::Value on the backend).
    const { error: e } = await api.POST("/api/config/import", { body: parsed as never });
    if (e) {
      error = "Restore failed — check the snapshot.";
      return;
    }
    notice = "Backup restored.";
    importText = "";
    showRestore = false;
    load();
  }
</script>

<h1 style="font-size:20px;margin-bottom:14px">Preferences</h1>
{#if error && !showRestore}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
{#if notice}<div class="badge" style="margin-bottom:12px">{notice}</div>{/if}

<div class="settings-groups">
  <h2 class="menu-caption">Currency</h2>
  <ul class="menu-list">
    <li>
      <label class="menu-row">
        <span>Base currency</span>
        <select
          class="select"
          value={settings?.base_currency_code ?? "NZD"}
          onchange={(e) => setBase(e.currentTarget.value)}
        >
          {#each currencies as c}<option value={c.code}>{c.code} — {c.name}</option>{/each}
        </select>
      </label>
    </li>
  </ul>
  <p class="menu-note">Reports are normalised into this currency.</p>

  <h2 class="menu-caption">Agent access (MCP)</h2>
  <ul class="menu-list">
    <li>
      <label class="menu-row">
        <span>Access</span>
        <select
          class="select"
          disabled={mcpLocked}
          value={settings?.mcp_mode ?? "off"}
          onchange={(e) => setMcpMode(e.currentTarget.value as McpMode)}
        >
          {#each mcpAllowed as mode}<option value={mode}>{MCP_LABELS[mode]}</option>{/each}
        </select>
      </label>
    </li>
  </ul>
  <div class="menu-note">
    <p>
      Lets an AI assistant read this ledger over
      <a href="https://modelcontextprotocol.io" target="_blank" rel="noreferrer">MCP</a>, and — on
      the last setting — file transactions and write rules.
      <strong>Turning this on sends transaction descriptions, which contain account numbers and
      payee names, to whichever model the assistant runs.</strong>
    </p>
    {#if mcpLocked}
      <p>
        Disabled on this server. Set the <code>SURE_MCP</code> environment variable to
        <code>read</code> or <code>write</code> and restart to make this choice available.
      </p>
    {:else if settings}
      <p>
        {#if settings.mcp_effective === "off"}
          Nothing is being served. Connect with
          <code>claude mcp add --transport http sure {location.origin}/mcp</code> once enabled.
        {:else}
          Serving <strong>{MCP_LABELS[settings.mcp_effective].toLowerCase()}</strong> access at
          <code>{location.origin}/mcp</code>. Changes apply immediately.
          {#if settings.mcp_ceiling !== "write"}
            <code>SURE_MCP</code> caps this at <code>{settings.mcp_ceiling}</code>.
          {/if}
        {/if}
      </p>
    {/if}
  </div>

  <h2 class="menu-caption">Backup &amp; restore</h2>
  <ul class="menu-list">
    <li>
      <button type="button" onclick={exportConfig}>
        <span class="grow">Export JSON</span><Icon name="download" size={18} />
      </button>
    </li>
    <li>
      <button type="button" onclick={() => ((error = null), (showRestore = true))}>
        <span class="grow">Restore from backup</span><Icon name="chevron-right" size={18} />
      </button>
    </li>
  </ul>
  <p class="menu-note">
    The whole configuration and data as one JSON file. Restoring <strong>replaces everything</strong>.
  </p>
</div>

<Sheet open={showRestore} title="Restore from backup" closeLabel="Cancel" onclose={() => (showRestore = false)}>
  <p class="sheet-warn">
    Restoring <strong>replaces everything</strong> — every account, transaction and setting — with
    what the snapshot holds.
  </p>
  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  <textarea
    class="mono"
    rows="8"
    aria-label="Snapshot JSON"
    placeholder="Paste a snapshot JSON here…"
    bind:value={importText}
  ></textarea>
  {#snippet footer()}
    <button type="button" class="btn btn-danger btn-block" onclick={importConfig} disabled={!importText.trim()}>
      Replace everything
    </button>
  {/snippet}
</Sheet>

<style>
  .settings-groups {
    max-width: 640px;
  }
  .menu-note p {
    margin: 0 0 6px;
  }
</style>
