<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Schemas } from "../lib/api";
  import { categoryColor } from "../lib/color";
  import {
    categoryOptions,
    MAX_CATEGORY_DEPTH,
    qualifiedName,
    rootIdOf,
    subtreeHeight,
    subtreeIds,
  } from "../lib/categories";
  import { resolvedTheme } from "../lib/theme.svelte";
  import DeleteSheet from "../lib/DeleteSheet.svelte";
  import Icon from "../lib/Icon.svelte";
  import ListRow from "../lib/ListRow.svelte";
  import Sheet from "../lib/Sheet.svelte";

  type Category = Schemas["Category"];
  type Node = Schemas["CategoryNode"];

  let tree = $state<Node[]>([]);
  let error = $state<string | null>(null);
  let loading = $state(true);

  let adding = $state(false);
  let editingId = $state<number | null>(null);
  let confirmDelete = $state<number | null>(null);
  let delError = $state<string | null>(null);
  let delBusy = $state(false);
  let busy = $state(false);
  /** The category whose sheet is open: its subcategories, and what you can do to it. */
  let viewId = $state<number | null>(null);
  let openSwipe = $state<number | null>(null);

  type CategoryKind = Schemas["CategoryKind"];

  // Add/edit form fields (one form open at a time, so a single set of state is fine).
  let fName = $state("");
  let fKind = $state<CategoryKind>("expense");
  let fParent = $state<number | "">("");
  let fColor = $state("");
  let fIcon = $state("");

  const KINDS: { value: CategoryKind; label: string }[] = [
    { value: "income", label: "Income" },
    { value: "expense", label: "Expense" },
    { value: "transfer", label: "Transfer" },
  ];

  type Row = { cat: Category; depth: number };
  function flatten(nodes: Node[], depth = 0, out: Row[] = []): Row[] {
    for (const n of nodes) {
      out.push({ cat: n.category, depth });
      flatten(n.children, depth + 1, out);
    }
    return out;
  }
  const rows = $derived(flatten(tree));
  const rowById = $derived(new Map(rows.map((r) => [r.cat.id, r])));
  const nodeById = $derived.by(() => {
    const m = new Map<number, Node>();
    const walk = (ns: Node[]) => ns.forEach((n) => (m.set(n.category.id, n), walk(n.children)));
    walk(tree);
    return m;
  });
  /** The same categories as a flat list, for the ancestor walks in `../lib/categories`. */
  const flatCategories = $derived(rows.map((r) => r.cat));

  /**
   * The categories that could legally be this one's parent. Offering the rest would just
   * hand the user a 422 from `sure_dal::categories::validate`: nesting is capped at
   * MAX_CATEGORY_DEPTH levels, and re-parenting drags the whole subtree along, so what fits
   * depends on how *tall* the category being edited is, not only on where it would land.
   * Its own descendants are excluded as well, since nesting under one is a cycle.
   */
  const descendants = $derived(editingId === null ? new Set<number>() : subtreeIds(flatCategories, editingId));
  const parentOptions = $derived.by(() => {
    const height = editingId === null ? 0 : subtreeHeight(flatCategories, editingId);
    return categoryOptions(flatCategories, { exclude: descendants }).filter(
      (o) => o.depth + 1 + height <= MAX_CATEGORY_DEPTH - 1,
    );
  });

  async function load() {
    loading = true;
    const { data, error: e } = await api.GET("/api/categories/tree", {});
    if (e) error = msgOf(e);
    tree = data ?? [];
    loading = false;
  }
  onMount(load);

  // A category's colour is its own if the user set one, else its *top-level* ancestor's
  // family shade, deepened by how far down the branch it sits — the same rule the money-flow
  // chart uses, so the two agree. Keying off `parent_id` instead would only reach one level
  // up, so a grandchild would start its own family rather than joining its grandparent's.
  const dark = $derived(resolvedTheme() === "dark");
  function colorOf(cat: Category, depth: number): string {
    return cat.color ?? categoryColor({ rootId: rootIdOf(flatCategories, cat.id), depth, dark });
  }

  function msgOf(e: unknown): string {
    return (e as { error?: { message?: string } })?.error?.message ?? "Something went wrong.";
  }

  function resetFields() {
    fName = "";
    fKind = "expense";
    fParent = "";
    fColor = "";
    fIcon = "";
    error = null;
  }
  function openAdd(parent: number | null = null) {
    resetFields();
    fParent = parent ?? "";
    if (parent !== null) fKind = rowById.get(parent)?.cat.kind ?? "expense";
    editingId = null;
    confirmDelete = null;
    viewId = null;
    adding = true;
  }
  function openEdit(cat: Category) {
    openSwipe = null;
    viewId = null;
    fName = cat.name;
    fKind = cat.kind;
    fParent = cat.parent_id ?? "";
    fColor = cat.color ?? "";
    fIcon = cat.icon ?? "";
    error = null;
    adding = false;
    confirmDelete = null;
    editingId = cat.id;
  }
  function closeForm() {
    adding = false;
    editingId = null;
    error = null;
  }

  async function save() {
    if (!fName.trim()) {
      error = "Name is required.";
      return;
    }
    busy = true;
    error = null;
    const body: Schemas["SaveCategory"] = {
      name: fName.trim(),
      kind: fKind,
      parent_id: fParent === "" ? null : Number(fParent),
      color: fColor.trim() || null,
      icon: fIcon.trim() || null,
    };
    if (editingId !== null) {
      const { error: e } = await api.PUT("/api/categories/{id}", {
        params: { path: { id: editingId } },
        body,
      });
      if (e) {
        error = msgOf(e);
        busy = false;
        return;
      }
    } else {
      const { error: e } = await api.POST("/api/categories", { body });
      if (e) {
        error = msgOf(e);
        busy = false;
        return;
      }
    }
    busy = false;
    closeForm();
    load();
  }

  function askDelete(id: number) {
    openSwipe = null;
    viewId = null;
    confirmDelete = id;
    delError = null;
    adding = false;
    editingId = null;
  }
  async function del(id: number) {
    delError = null;
    delBusy = true;
    const { error: e } = await api.DELETE("/api/categories/{id}", { params: { path: { id } } });
    delBusy = false;
    if (e) {
      delError = msgOf(e);
      return;
    }
    confirmDelete = null;
    load();
  }

  function kindLabel(k: CategoryKind): string {
    return KINDS.find((x) => x.value === k)?.label ?? k;
  }
  function countLabel(n: number): string {
    return n === 0 ? "" : `${n} ${n === 1 ? "subcategory" : "subcategories"}`;
  }
  const viewing = $derived(viewId === null ? null : (rowById.get(viewId) ?? null));
  const deleting = $derived(confirmDelete === null ? null : (rowById.get(confirmDelete) ?? null));
</script>

<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <h1 style="font-size:20px">Categories</h1>
  <button class="btn btn-primary btn-sm" onclick={() => openAdd()}>+ New category</button>
</div>

{#snippet catRow(cat: Category, depth: number, inSheet: boolean)}
  {const n = $derived(nodeById.get(cat.id)?.children.length ?? 0)}
  <ListRow
    title={cat.icon ? `${cat.icon} ${cat.name}` : cat.name}
    subtitle={[inSheet ? "" : kindLabel(cat.kind), countLabel(n)].filter(Boolean).join(" · ") || undefined}
    dot={colorOf(cat, depth)}
    label={cat.name}
    onclick={() => ((openSwipe = null), (viewId = cat.id))}
    swipeOpen={!inSheet && openSwipe === cat.id}
    onswipeopen={() => (openSwipe = cat.id)}
    onswipeclose={() => {
      if (openSwipe === cat.id) openSwipe = null;
    }}
    onswipefull={() => askDelete(cat.id)}
  >
    {#snippet actions()}
      <button type="button" class="sw-edit" onclick={() => openEdit(cat)}>Edit</button>
      <button type="button" class="sw-del" onclick={() => askDelete(cat.id)}>Delete</button>
    {/snippet}
  </ListRow>
{/snippet}

{#if loading}
  <div class="row" style="justify-content:center;padding:40px"><span class="spinner"></span></div>
{:else}
  {#if error && !adding && editingId === null}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  <section class="card">
    <h2>Categories · {rows.length}</h2>
    {#if rows.length === 0}
      <div class="empty">No categories yet.</div>
    {:else}
      <div class="list-group">
        {#each tree as n (n.category.id)}
          {@render catRow(n.category, 0, false)}
        {/each}
      </div>
    {/if}
  </section>
{/if}

<!-- A category's own page, iOS-style: what it is, its subcategories (each opening its own
     sheet in this one's place), and what you can do to it. -->
<Sheet open={viewing !== null} title={viewing?.cat.name ?? ""} onclose={() => (viewId = null)}>
  {#if viewing}
    {const { cat, depth } = $derived(viewing)}
    {const children = $derived(nodeById.get(cat.id)?.children ?? [])}
    <div class="sheet-summary">
      <span class="pill" style="--c:{colorOf(cat, depth)}">
        {#if cat.icon}<span>{cat.icon}</span>{/if}{cat.name}
      </span>
      <div class="small muted" style="margin-top:6px">
        {kindLabel(cat.kind)}{depth > 0 ? ` · ${qualifiedName(flatCategories, cat.id)}` : ""}
      </div>
    </div>
    {#if cat.parent_id !== null && cat.parent_id !== undefined}
      {const parent = $derived(rowById.get(cat.parent_id))}
      {#if parent}
        <ul class="menu-list">
          <li>
            <button type="button" onclick={() => (viewId = parent.cat.id)}>
              <Icon name="chevron-left" size={18} /><span class="grow">{parent.cat.name}</span>
            </button>
          </li>
        </ul>
      {/if}
    {/if}
    {#if children.length > 0}
      <p class="menu-caption">Subcategories</p>
      <div class="list-group inset">
        {#each children as c (c.category.id)}
          {@render catRow(c.category, depth + 1, true)}
        {/each}
      </div>
    {/if}
    <ul class="menu-list">
      {#if depth + 1 <= MAX_CATEGORY_DEPTH - 1}
        <li>
          <button type="button" onclick={() => openAdd(cat.id)}>
            <span class="grow">Add subcategory</span><Icon name="plus" size={18} />
          </button>
        </li>
      {/if}
      <li>
        <button type="button" onclick={() => openEdit(cat)}>
          <span class="grow">Edit details</span><Icon name="chevron-right" size={18} />
        </button>
      </li>
    </ul>
    <ul class="menu-list">
      <li><button type="button" class="danger" onclick={() => askDelete(cat.id)}>Delete category</button></li>
    </ul>
  {/if}
</Sheet>

<Sheet
  open={adding || editingId !== null}
  title={editingId !== null ? `Edit ${rowById.get(editingId)?.cat.name ?? "category"}` : "New category"}
  closeLabel="Cancel"
  onclose={closeForm}
>
  {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
  <div class="grid" style="grid-template-columns:1fr;gap:12px">
    <label class="field">Name<input class="input" bind:value={fName} /></label>
    <label class="field">Kind
      <select class="select" bind:value={fKind}>
        {#each KINDS as k}<option value={k.value}>{k.label}</option>{/each}
      </select>
    </label>
    <label class="field">Parent
      <select class="select" bind:value={fParent}>
        <option value="">No parent</option>
        {#each parentOptions as o (o.id)}
          <option value={o.id}>{o.label}</option>
        {/each}
      </select>
    </label>
    <label class="field">Colour<input class="input" bind:value={fColor} placeholder="#e99537 (auto)" /></label>
    <label class="field">Icon<input class="input" bind:value={fIcon} placeholder="optional" /></label>
  </div>
  {#snippet footer()}
    <button type="button" class="btn btn-primary btn-block" onclick={save} disabled={busy}>
      {editingId !== null ? "Save" : "Create"}
    </button>
  {/snippet}
</Sheet>

<DeleteSheet
  noun="category"
  name={deleting?.cat.name ?? null}
  consequence={(nodeById.get(confirmDelete ?? -1)?.children.length ?? 0) > 0 ? "and its subcategories" : undefined}
  error={delError}
  busy={delBusy}
  onconfirm={() => confirmDelete !== null && del(confirmDelete)}
  onclose={() => ((confirmDelete = null), (delError = null))}
/>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 14px;
    border-radius: 999px;
    font-size: 16px;
    font-weight: 600;
    color: var(--c);
    background: color-mix(in srgb, var(--c) 16%, transparent);
  }
</style>
