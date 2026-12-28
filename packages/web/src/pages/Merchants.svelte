<script lang="ts">
  import { onMount } from "svelte";
  import { api, colorFor, type Schemas } from "../lib/api";
  import { categoryOptions, qualifiedName } from "../lib/categories";
  import DeleteSheet from "../lib/DeleteSheet.svelte";
  import ListRow from "../lib/ListRow.svelte";
  import Sheet from "../lib/Sheet.svelte";

  let merchants = $state<Schemas["Merchant"][]>([]);
  let categories = $state<Schemas["Category"][]>([]);
  let error = $state<string | null>(null);
  let loading = $state(true);

  let showAdd = $state(false);
  let editing = $state<number | null>(null);
  let confirmDelete = $state<number | null>(null);
  let delError = $state<string | null>(null);
  let delBusy = $state(false);
  let openSwipe = $state<number | null>(null);

  type Form = { name: string; category_id: number | ""; note: string };
  const blank = (): Form => ({ name: "", category_id: "", note: "" });
  let af = $state<Form>(blank());
  let ef = $state<Form>(blank());

  const catById = $derived(new Map(categories.map((c) => [c.id, c])));

  async function load() {
    loading = true;
    const [m, c] = await Promise.all([
      api.GET("/api/merchants", {}),
      api.GET("/api/categories", {}),
    ]);
    merchants = m.data ?? [];
    categories = c.data ?? [];
    loading = false;
  }
  onMount(load);

  function body(f: Form): Schemas["SaveMerchant"] {
    return {
      name: f.name.trim(),
      category_id: f.category_id === "" ? null : Number(f.category_id),
      note: f.note.trim() === "" ? null : f.note.trim(),
    };
  }

  // 409 => the case-insensitive unique name is taken; otherwise fall back to the API's
  // message so validation (422) errors still surface something readable.
  function msgFor(e: unknown, status: number | undefined, fallback: string): string {
    if (status === 409) return "A merchant with that name already exists.";
    return (e as { error?: { message?: string } })?.error?.message ?? fallback;
  }

  function openAdd() {
    af = blank();
    showAdd = true;
    editing = null;
    confirmDelete = null;
    error = null;
  }

  async function addMerchant() {
    if (!af.name.trim()) return;
    error = null;
    const { error: e, response } = await api.POST("/api/merchants", { body: body(af) });
    if (e) {
      error = msgFor(e, response?.status, "Failed to add merchant.");
      return;
    }
    showAdd = false;
    af = blank();
    load();
  }

  function startEdit(m: Schemas["Merchant"]) {
    openSwipe = null;
    editing = m.id;
    ef = { name: m.name, category_id: m.category_id ?? "", note: m.note ?? "" };
    showAdd = false;
    confirmDelete = null;
    error = null;
  }

  async function saveEdit(id: number) {
    if (!ef.name.trim()) return;
    error = null;
    const { error: e, response } = await api.PUT("/api/merchants/{id}", {
      params: { path: { id } },
      body: body(ef),
    });
    if (e) {
      error = msgFor(e, response?.status, "Failed to save merchant.");
      return;
    }
    editing = null;
    load();
  }

  function askDelete(id: number) {
    openSwipe = null;
    confirmDelete = id;
    delError = null;
    editing = null;
  }
  async function del(id: number) {
    delError = null;
    delBusy = true;
    const { error: e } = await api.DELETE("/api/merchants/{id}", { params: { path: { id } } });
    delBusy = false;
    if (e) {
      delError = (e as { error?: { message?: string } }).error?.message ?? "Couldn't delete this merchant.";
      return;
    }
    confirmDelete = null;
    load();
  }

  const editingMerchant = $derived(editing === null ? null : (merchants.find((m) => m.id === editing) ?? null));
  const deletingMerchant = $derived(
    confirmDelete === null ? null : (merchants.find((m) => m.id === confirmDelete) ?? null),
  );
  const subtitleFor = (m: Schemas["Merchant"]) => {
    const cat = m.category_id != null ? catById.get(m.category_id) : null;
    const parts = [cat ? qualifiedName(categories, cat.id) || cat.name : "No default category"];
    if (m.note) parts.push(m.note);
    return parts.join(" · ");
  };
</script>

<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <h1 style="font-size:20px">Merchants</h1>
  <button class="btn btn-primary btn-sm" onclick={openAdd}>+ New merchant</button>
</div>

{#snippet fields(f: Form)}
  <div class="grid" style="grid-template-columns:1fr;gap:12px">
    <label class="field">Name
      <input class="input" bind:value={f.name} placeholder="e.g. Netflix" />
    </label>
    <label class="field">Default category
      <select class="select" bind:value={f.category_id}>
        <option value="">— none —</option>
        {#each categoryOptions(categories) as o}<option value={o.id}>{o.label}</option>{/each}
      </select>
    </label>
    <label class="field">Note
      <input class="input" bind:value={f.note} placeholder="optional" />
    </label>
  </div>
{/snippet}

{#if loading}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{:else}
  <section class="card">
    <h2>Merchants · {merchants.length}</h2>
    {#if merchants.length === 0}
      <div class="empty">No merchants yet — add one to categorise transactions automatically.</div>
    {:else}
      <div class="list-group">
        {#each merchants as m (m.id)}
          <ListRow
            title={m.name}
            subtitle={subtitleFor(m)}
            onclick={() => startEdit(m)}
            swipeOpen={openSwipe === m.id}
            onswipeopen={() => (openSwipe = m.id)}
            onswipeclose={() => {
              if (openSwipe === m.id) openSwipe = null;
            }}
            onswipefull={() => askDelete(m.id)}
          >
            {#snippet leading()}
              <span class="avatar" style="background:{colorFor(m.id)}">{m.name.charAt(0).toUpperCase()}</span>
            {/snippet}
            {#snippet actions()}
              <button type="button" class="sw-edit" onclick={() => startEdit(m)}>Edit</button>
              <button type="button" class="sw-del" onclick={() => askDelete(m.id)}>Delete</button>
            {/snippet}
          </ListRow>
        {/each}
      </div>
    {/if}
  </section>
{/if}

<Sheet open={showAdd} title="New merchant" closeLabel="Cancel" onclose={() => (showAdd = false)}>
  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  {@render fields(af)}
  {#snippet footer()}
    <button type="button" class="btn btn-primary btn-block" onclick={addMerchant} disabled={!af.name.trim()}>Add merchant</button>
  {/snippet}
</Sheet>

<Sheet open={editingMerchant !== null} title="Edit merchant" closeLabel="Cancel" onclose={() => (editing = null)}>
  {#if editingMerchant}
    {const m = $derived(editingMerchant)}
    {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
    {@render fields(ef)}
    <ul class="menu-list" style="margin-top:16px">
      <li><button type="button" class="danger" onclick={() => askDelete(m.id)}>Delete merchant</button></li>
    </ul>
  {/if}
  {#snippet footer()}
    <button
      type="button"
      class="btn btn-primary btn-block"
      onclick={() => editing !== null && saveEdit(editing)}
      disabled={!ef.name.trim()}>Save</button
    >
  {/snippet}
</Sheet>

<DeleteSheet
  noun="merchant"
  name={deletingMerchant?.name ?? null}
  error={delError}
  busy={delBusy}
  onconfirm={() => confirmDelete !== null && del(confirmDelete)}
  onclose={() => ((confirmDelete = null), (delError = null))}
/>
