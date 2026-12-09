<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { people, refresh, personColor, initials, placeholders, type Person } from "../lib/people.svelte";
  import DeleteSheet from "../lib/DeleteSheet.svelte";
  import ListRow from "../lib/ListRow.svelte";
  import Sheet from "../lib/Sheet.svelte";

  let error = $state<string | null>(null);
  let loading = $state(true);
  let showAdd = $state(false);
  let editing = $state<number | null>(null);
  let confirmDelete = $state<number | null>(null);
  let delError = $state<string | null>(null);
  let delBusy = $state(false);
  let openSwipe = $state<number | null>(null);

  // A small fixed palette rather than a colour picker: these show up as chart series and
  // badges next to money, so they need to stay legible on both themes.
  const SWATCHES = ["#7c5cff", "#12b981", "#f59e0b", "#ef4444", "#0ea5e9", "#ec4899"];

  type Form = { name: string; color: string };
  const blank = (): Form => ({ name: "", color: SWATCHES[people.list.length % SWATCHES.length] });
  let af = $state<Form>(blank());
  let ef = $state<Form>(blank());

  async function load() {
    loading = true;
    await refresh();
    error = people.error;
    loading = false;
  }
  onMount(load);

  function msgFor(e: unknown, status: number | undefined, fallback: string): string {
    if (status === 409) return "Someone in the household already has that name.";
    return (e as { error?: { message?: string } })?.error?.message ?? fallback;
  }

  function openAdd() {
    af = blank();
    showAdd = true;
    editing = null;
    confirmDelete = null;
    error = null;
  }

  async function addPerson() {
    if (!af.name.trim()) return;
    error = null;
    const { error: e, response } = await api.POST("/api/people", {
      body: { name: af.name.trim(), color: af.color, sort_order: people.list.length },
    });
    if (e) {
      error = msgFor(e, response?.status, "Failed to add this person.");
      return;
    }
    showAdd = false;
    load();
  }

  function startEdit(p: Person) {
    openSwipe = null;
    editing = p.id;
    ef = { name: p.name, color: p.color ?? personColor(p) };
    showAdd = false;
    confirmDelete = null;
    error = null;
  }

  async function saveEdit(p: Person) {
    if (!ef.name.trim()) return;
    error = null;
    const { error: e, response } = await api.PUT("/api/people/{id}", {
      params: { path: { id: p.id } },
      body: { name: ef.name.trim(), color: ef.color, sort_order: p.sort_order },
    });
    if (e) {
      error = msgFor(e, response?.status, "Failed to save this person.");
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
    const { error: e } = await api.DELETE("/api/people/{id}", { params: { path: { id } } });
    delBusy = false;
    if (e) {
      // 409 while accounts are still attributed to them — the message names those accounts.
      delError =
        (e as { error?: { message?: string } }).error?.message ?? "Couldn't remove this person.";
      return;
    }
    confirmDelete = null;
    load();
  }

  const editingPerson = $derived(editing === null ? null : (people.list.find((p) => p.id === editing) ?? null));
  const deletingPerson = $derived(
    confirmDelete === null ? null : (people.list.find((p) => p.id === confirmDelete) ?? null),
  );
</script>

<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <div>
    <h1 style="font-size:20px">Household</h1>
    <div class="muted small">
      Who shares these finances, what each of them earns, and how their pay is recognised when it
      lands.
    </div>
  </div>
  <button class="btn btn-primary btn-sm" onclick={openAdd}>+ Add person</button>
</div>

{#if placeholders().length > 0}
  <div class="placeholder-banner small">
    Accounts have to belong to someone, so accounts that predate this feature were given to a
    stand-in rather than guessed at. Rename it below if they're all one person's, or re-attribute
    them from the Accounts page.
  </div>
{/if}

{#snippet fields(f: Form)}
  <div class="grid" style="grid-template-columns:1fr;gap:12px">
    <label class="field"
      >Name
      <input class="input" bind:value={f.name} placeholder="e.g. Sam" />
    </label>
    <div class="field">
      <span>Colour</span>
      <div class="swatches">
        {#each SWATCHES as c}
          <button
            type="button"
            class="swatch"
            class:selected={f.color === c}
            style="background:{c}"
            aria-label="Use colour {c}"
            aria-pressed={f.color === c}
            onclick={() => (f.color = c)}
          ></button>
        {/each}
      </div>
    </div>
  </div>
{/snippet}

{#if loading}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{:else}
  {#if error && !showAdd && editing === null}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  <section class="card">
    <h2>People · {people.list.length}</h2>
    {#if people.list.length === 0}
      <div class="empty">Nobody yet — add the two of you to start attributing accounts.</div>
    {:else}
      <div class="list-group">
        {#each people.list as p (p.id)}
          <ListRow
            title={p.name}
            subtitle={p.placeholder ? "Placeholder — rename, or re-attribute their accounts" : undefined}
            muted={p.placeholder}
            onclick={() => startEdit(p)}
            swipeOpen={openSwipe === p.id}
            onswipeopen={() => (openSwipe = p.id)}
            onswipeclose={() => {
              if (openSwipe === p.id) openSwipe = null;
            }}
            onswipefull={() => askDelete(p.id)}
          >
            {#snippet leading()}
              <span class="avatar" style="background:{personColor(p)}">{initials(p.name)}</span>
            {/snippet}
            {#snippet actions()}
              <button type="button" class="sw-edit" onclick={() => startEdit(p)}>Edit</button>
              <button type="button" class="sw-del" onclick={() => askDelete(p.id)}>Remove</button>
            {/snippet}
          </ListRow>
        {/each}
      </div>
    {/if}
  </section>
{/if}

<Sheet open={showAdd} title="Add someone" closeLabel="Cancel" onclose={() => (showAdd = false)}>
  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  {@render fields(af)}
  {#snippet footer()}
    <button type="button" class="btn btn-primary btn-block" onclick={addPerson} disabled={!af.name.trim()}>Add</button>
  {/snippet}
</Sheet>

<Sheet open={editingPerson !== null} title="Edit person" closeLabel="Cancel" onclose={() => (editing = null)}>
  {#if editingPerson}
    {@const p = editingPerson}
    {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
    {@render fields(ef)}
    <ul class="menu-list" style="margin-top:16px">
      <li><button type="button" class="danger" onclick={() => askDelete(p.id)}>Remove from household</button></li>
    </ul>
  {/if}
  {#snippet footer()}
    <button
      type="button"
      class="btn btn-primary btn-block"
      onclick={() => editingPerson && saveEdit(editingPerson)}
      disabled={!ef.name.trim()}>Save</button
    >
  {/snippet}
</Sheet>

<DeleteSheet
  verb="Remove"
  noun="person"
  name={deletingPerson?.name ?? null}
  note="They leave the household. Any accounts still attributed to them have to be re-attributed first."
  error={delError}
  busy={delBusy}
  onconfirm={() => confirmDelete !== null && del(confirmDelete)}
  onclose={() => ((confirmDelete = null), (delError = null))}
/>

<style>
  .placeholder-banner {
    margin-bottom: 14px;
    padding: 12px 14px;
    border: 1px solid color-mix(in srgb, var(--accent) 30%, var(--border));
    border-radius: var(--r);
    background: color-mix(in srgb, var(--accent) 6%, transparent);
    color: var(--text-muted);
  }
  .swatches {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
  }
  .swatch {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 2px solid transparent;
    box-shadow: inset 0 0 0 2px var(--bg-elev, var(--surface));
    cursor: pointer;
    padding: 0;
  }
  .swatch.selected {
    border-color: var(--text);
  }
  .swatch:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
