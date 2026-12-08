<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api, formatMoney, formatDate, formatDateLong, type Schemas } from "../lib/api";
  import { categoryColor } from "../lib/color";
  import { categoryOptions, depthOf, qualifiedName, rootIdOf } from "../lib/categories";
  import { resolvedTheme } from "../lib/theme.svelte";
  import { ICONS } from "../lib/icons";
  import { RANGES, activeRange, filters, periodLinkParams, type RangeKey } from "../lib/state.svelte";
  import ValuationPanel from "../lib/ValuationPanel.svelte";
  import BrokeragePanel from "../lib/BrokeragePanel.svelte";
  import EquityPanel from "../lib/EquityPanel.svelte";
  import { queryParams, router } from "../lib/router.svelte";
  import Icon from "../lib/Icon.svelte";
  import Sheet from "../lib/Sheet.svelte";
  import SwipeRow from "../lib/SwipeRow.svelte";
  import {
    people,
    ensureLoaded as ensurePeopleLoaded,
    ownershipLabel,
    ownershipColor,
    ownershipKey,
    ownershipFromKey,
    ownershipOptions,
  } from "../lib/people.svelte";

  // Deep links via the hash query, read once at mount:
  //   ?tx=<id>        highlight & scroll to a transaction (from the rules audit log)
  //   ?category=<id>  filter to a category and its whole subtree (from the overview pies)
  //   ?account=<id>   filter to a single account (from the accounts list)
  //   ?type=<kind>    filter to income or outgoings (from the overview pies/Sankey)
  //   ?range=<key>    apply a preset time range
  const params = new URLSearchParams(router.path.split("?")[1] ?? "");
  if (params.get("cashflow") === "1" || params.has("cashflow_account")) filters.includeExcludedFromCashflow = params.get("include_excluded") === "1";
  const num = (v: string | null) => (v && Number.isFinite(Number(v)) ? Number(v) : null);
  const isRangeKey = (v: string | null): v is RangeKey => !!v && RANGES.some((r) => r.key === v);
  type TypeFilter = "" | "income" | "expense";
  const isTypeFilter = (v: string | null): v is Exclude<TypeFilter, ""> => v === "income" || v === "expense";
  const highlightId = num(params.get("tx"));
  // `?category=` carries either an id or the literal `none` — see `categoryId` below for the
  // three states it selects between.
  const paramCategory = params.get("category") === "none" ? "none" : num(params.get("category"));
  const paramAccount = num(params.get("account"));
  const paramType = params.get("type");
  const paramRange = params.get("range");
  // Shareable links preserve the date window, search text, sort and filters.
  const isDate = (v: string | null): v is string => !!v && /^\d{4}-\d{2}-\d{2}$/.test(v);
  const paramStart = params.get("start");
  const paramEnd = params.get("end");
  const paramSearch = params.get("q") ?? "";

  type Tx = Schemas["Transaction"];
  type Val = Schemas["Valuation"];
  type Account = Schemas["Account"];
  type Category = Schemas["Category"];
  type Merchant = Schemas["Merchant"];

  // The rows loaded so far, already filtered and ordered by the server (`/api/transactions/feed`):
  // every filter, the search and the sort run there, so this is only ever a prefix of the full
  // list and grows as it scrolls.
  let txns = $state<Tx[]>([]);
  // The order `txns` is actually in — the last one the server answered, which trails `sortKey` /
  // `sortDir` for the length of a round trip. Everything that depends on the rows' order reads
  // this: grouping by day the moment Date is chosen, over rows still in category order, splits
  // one day into several groups (and duplicates their keys).
  let shown = $state<{ sort: "date" | "description" | "category" | "amount"; dir: "asc" | "desc" }>({ sort: "date", dir: "desc" });
  // Where the next page starts; null once the list is exhausted.
  let nextCursor = $state<string | null>(null);
  let loadingMore = $state(false);
  // Each day's count and net over the *whole* filtered set — the server's, because a day the
  // loaded prefix only partly covers would otherwise head with a partial total.
  let dayTotals = $state<Map<string, { count: number; net: number }>>(new Map());
  // The stat bar's figures, over the whole filtered set rather than what has loaded.
  let summary = $state<{ count: number; income: number; expenses: number }>({ count: 0, income: 0, expenses: 0 });
  let valuations = $state<Val[]>([]);
  // Every source by default. Filtering to `manual` made an account whose value is *only* ever
  // synced — a loan the lender reports a balance for and nothing else — render an empty page,
  // which is the opposite of the point. The bound below is what keeps a brokerage account's
  // daily series from drowning its own history.
  let onlyMyValues = $state(false);
  // Whether `onlyMyValues` was turned on for the reader rather than by them, so switching to an
  // account that has no panel puts it back rather than silently hiding a synced-only account's
  // entire history — the failure the comment above records.
  let valuesNarrowedForPanel = $state(false);
  let showValuation = $state(false);
  let accounts = $state<Account[]>([]);
  let categories = $state<Category[]>([]);
  let merchants = $state<Merchant[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);

  let accountId = $state<number | "">(paramAccount ?? "");
  let cashflowOnly = $state(params.get("cashflow") === "1");
  let cashflowAccountId = $state<number | "">(num(params.get("cashflow_account")) ?? "");
  // Three states: "" is every category, "none" is only the rows that have no category at all
  // (the ones the list shows as "Uncategorised"), and an id is that category and its subtree.
  // "none" is a filter no category id can express — a row's `category_id` is null, not a
  // sentinel row in the table — so it needs its own value here rather than a magic id.
  type CategoryFilter = number | "" | "none";
  let categoryId = $state<CategoryFilter>(paramCategory ?? "");
  let typeFilter = $state<TypeFilter>(isTypeFilter(paramType) ? paramType : "");
  let search = $state(paramSearch);
  // What the server is asked to match: `search` once typing pauses, so each keystroke is not
  // its own round trip.
  let searchQuery = $state(paramSearch.trim());
  $effect(() => {
    const next = search.trim();
    if (next === untrack(() => searchQuery)) return;
    const t = setTimeout(() => (searchQuery = next), 250);
    return () => clearTimeout(t);
  });

  // Every column label in the header bar is a sort control. The default — date, newest first —
  // is the reference's grouped view; any other key or direction renders the flat list instead
  // (see `grouped` below), since a day heading assumes consecutive rows share a day.
  type SortKey = "date" | "description" | "category" | "amount";
  const SORT_KEYS = ["date", "description", "category", "amount"] as const;
  const isSortKey = (v: string | null): v is SortKey => SORT_KEYS.some((k) => k === v);
  // A column's *first* click sorts it the way that column is actually useful — newest dates
  // and biggest amounts first, names A→Z. Clicking the column that's already active flips it,
  // so both directions stay one click away.
  const DEFAULT_DIR: Record<SortKey, "asc" | "desc"> = {
    date: "desc",
    description: "asc",
    category: "asc",
    amount: "desc",
  };
  const paramSort = params.get("sort");
  const paramDir = params.get("dir");
  let sortKey = $state<SortKey>(isSortKey(paramSort) ? paramSort : "date");
  let sortDir = $state<"asc" | "desc">(
    paramDir === "asc" || paramDir === "desc" ? paramDir : DEFAULT_DIR[isSortKey(paramSort) ? paramSort : "date"],
  );
  function setSort(key: SortKey) {
    if (sortKey === key) sortDir = sortDir === "asc" ? "desc" : "asc";
    else {
      sortKey = key;
      sortDir = DEFAULT_DIR[key];
    }
  }
  const sortLabel = (key: SortKey) =>
    sortKey !== key ? "not sorted" : sortDir === "asc" ? "sorted ascending" : "sorted descending";
  // The phone has no column header to click, so the same four sorts are a control in the filter
  // sheet — named for what a person calls them, not for the column that used to carry them.
  const SORT_OPTIONS: { key: SortKey; label: string }[] = [
    { key: "date", label: "Date" },
    { key: "description", label: "Name" },
    { key: "category", label: "Category" },
    { key: "amount", label: "Amount" },
  ];
  // Time range / cashflow exclusion are the header's shared filters (App.svelte), not page-local —
  // deep links still get to steer them, though: an explicit `?range=` wins, and a
  // deep-linked transaction/account (which implies "show me everything relevant", not
  // just whatever slice happens to be selected) widens to "all" if no range was given.
  // Runs once per navigation here (this page remounts fresh on every route change), so
  // it behaves like the one-time default the local state used to be, without fighting
  // the user's choice on every subsequent render.
  if (isDate(paramStart) && isDate(paramEnd)) {
    // An explicit shared window wins over any preset range.
    filters.custom = { from: paramStart, to: paramEnd };
  } else if (isRangeKey(paramRange)) {
    filters.range = paramRange;
    filters.custom = null;
  } else if (highlightId != null || paramAccount != null) {
    filters.range = "all";
    filters.custom = null;
  }

  let showAdd = $state(false);
  let form = $state({
    account_id: 0,
    posted_at: new Date().toISOString().slice(0, 10),
    amount: "",
    description: "",
    category_id: "" as number | "",
    merchant_id: "" as number | "",
    exclude_from_cashflow: false,
  });

  const accountName = $derived(new Map(accounts.map((a) => [a.id, a.name])));
  const accountClass = $derived(new Map(accounts.map((a) => [a.id, a.class])));
  const accountKind = $derived(new Map(accounts.map((a) => [a.id, a.kind])));

  /**
   * Which units x price panel belongs on this page, when it is showing one account.
   *
   * An investment account's history is not a list of transactions — it has none. What it has is
   * how many units are held, when that changed, and what one is worth, which is what the panel
   * shows. This page is where you land when you open an account, so this is where that belongs:
   * leaving it only on the settings list meant an account's own page showed an empty ledger and
   * a wall of revaluations instead of the thing being tracked.
   */
  // A panel account's valuations are one row per vesting tranche or priced day — dozens to
  // hundreds of near-identical entries that bury everything else on the page, and all of them
  // already listed under the panel's own Valuations tab. Narrow to hand-set values for those,
  // and undo it on the way out so an account whose value is *only* ever synced still shows its
  // history (the failure recorded beside `onlyMyValues`). Only ever overrides the flag it set
  // itself, so a reader who ticks the box keeps their choice.
  $effect(() => {
    const wantsNarrow = unitsPanel !== null;
    if (wantsNarrow && !onlyMyValues) {
      onlyMyValues = true;
      valuesNarrowedForPanel = true;
    } else if (!wantsNarrow && valuesNarrowedForPanel) {
      onlyMyValues = false;
      valuesNarrowedForPanel = false;
    }
  });

  const unitsPanel = $derived.by((): "equity" | "holdings" | null => {
    if (accountId === "") return null;
    const kind = accountKind.get(Number(accountId));
    if (kind === "shares_private") return "equity";
    if (kind === "brokerage" || kind === "shares_nz" || kind === "shares_us") return "holdings";
    return null;
  });
  // Exhaustive by type: a new `ValuationSource` variant is a compile error here.
  const VALUATION_SOURCE_LABEL: Record<Schemas["ValuationSource"], string> = {
    manual: "manual",
    cron: "scheduled",
    provider: "synced",
    brokerage: "from holdings",
    equity: "from grant",
    estimate: "estimated",
  };
  const accountOwnership = $derived(new Map(accounts.map((a) => [a.id, a.ownership])));
  /**
   * Who a transaction belongs to: its own override, or — the usual case — its account's
   * owner. Mirrors `sure_core::effective_ownership`; resolved here rather than sent per row
   * because the page already holds every account.
   */
  function ownerOf(t: Tx): { ownership: Schemas["Ownership"]; inherited: boolean } | null {
    const account = accountOwnership.get(t.account_id);
    if (t.ownership) return { ownership: t.ownership, inherited: false };
    return account ? { ownership: account, inherited: true } : null;
  }
  const currencyOf = $derived(new Map(accounts.map((a) => [a.id, a.currency_code])));
  const merchantName = $derived(new Map(merchants.map((m) => [m.id, m.name])));

  // The reference's date-grouped, stat-headed layout only reads correctly while the list is
  // in its natural newest-first order; any other sort falls back to the flat list, where each
  // row carries its own date in the sub-line instead. Clicking a column header from the grouped
  // view re-sorts (switching to that flat list); clicking Date returns here — so the grouped
  // view is never a dead end, and no sort column is ever unreachable.
  const grouped = $derived(shown.sort === "date" && shown.dir === "desc");

  const catById = $derived(new Map(categories.map((c) => [c.id, c])));
  const txName = (t: Tx) => merchantName.get(t.merchant_id ?? -1) ?? t.merchant ?? t.description ?? "";

  // Amounts can span currencies; the stat/day totals are shown in a single representative
  // currency (the filtered account's, else the first row's) — a deliberate approximation, not a
  // converted total.
  const statCurrency = $derived(
    accountId !== "" ? (currencyOf.get(accountId) ?? "NZD") : (txns[0]?.currency_code ?? "NZD"),
  );

  // A valuation is a *level*, not a movement, so it is never part of `txns` — which the day
  // totals and the stat bar describe. Merging only at render time keeps those correct by
  // construction rather than by remembering a guard at each one.
  type HistoryRow =
    | { kind: "tx"; key: string; date: string; tx: Tx }
    | { kind: "val"; key: string; date: string; val: Val };

  const visibleValuations = $derived.by(() => {
    if (accountId === "") return [];
    const { from, to } = activeRange();
    return valuations.filter((v) => (!from || v.as_of >= from) && (!to || v.as_of <= to));
  });

  // A valuation is placed among the loaded rows only once the list has reached its date: while
  // older pages are still to come, one dated before the last loaded row would otherwise sit at
  // the bottom, ahead of the transactions that belong above it.
  const loadedValuations = $derived.by(() => {
    const last = txns[txns.length - 1]?.posted_at.slice(0, 10);
    if (nextCursor === null || !last) return visibleValuations;
    return visibleValuations.filter((v) => (shown.dir === "desc" ? v.as_of >= last : v.as_of <= last));
  });

  const historyRows = $derived.by<HistoryRow[]>(() => {
    const txRows: HistoryRow[] = txns.map((t) => ({
      kind: "tx",
      key: `tx-${t.id}`,
      date: t.posted_at.slice(0, 10),
      tx: t,
    }));
    // Only under a date sort: a valuation has no description, category or amount, so it has no
    // position in an ordering over those columns.
    if (shown.sort !== "date" || loadedValuations.length === 0) return txRows;
    const valRows: HistoryRow[] = loadedValuations.map((v) => ({
      kind: "val",
      key: `val-${v.id}`,
      date: v.as_of,
      val: v,
    }));
    const dir = shown.dir === "asc" ? 1 : -1;
    return [...txRows, ...valRows].sort((a, b) => {
      if (a.date !== b.date) return a.date < b.date ? -dir : dir;
      // Within a day: the movements, then the level they landed at.
      if (a.kind !== b.kind) return a.kind === "tx" ? -1 : 1;
      return a.kind === "tx" && b.kind === "tx" ? a.tx.id - b.tx.id : 0;
    });
  });

  // The reference nests each day as its own two-tier card (a subtle outer wrapper holding a
  // brighter inner card of rows) — bucket the loaded rows into contiguous same-day runs to
  // render that. Only meaningful when `grouped` (the rows are already date-desc, so same-day
  // rows are always contiguous); otherwise rows render flat with no day wrapper.
  const renderGroups = $derived.by(() => {
    const out: { dateKey: string; rows: HistoryRow[] }[] = [];
    for (const r of historyRows) {
      const last = out[out.length - 1];
      if (last && last.dateKey === r.date) last.rows.push(r);
      else out.push({ dateKey: r.date, rows: [r] });
    }
    return out;
  });
  // Reflect the whole filter state into the hash query so the URL is a shareable link (the
  // reference keeps its filters and date window in the URL for exactly this reason). Kept in
  // sync on every relevant change below.
  function syncUrl() {
    const p = new URLSearchParams();
    // A deep-linked row stays named, first, as the link that opened the page had it — so a
    // refresh finds and highlights it again.
    if (highlightId != null) p.set("tx", String(highlightId));
    if (cashflowOnly) p.set("cashflow", "1");
    if (filters.includeExcludedFromCashflow) p.set("include_excluded", "1");
    if (cashflowAccountId !== "") p.set("cashflow_account", String(cashflowAccountId));
    if (categoryId !== "") p.set("category", String(categoryId));
    if (accountId !== "") p.set("account", String(accountId));
    if (typeFilter) p.set("type", typeFilter);
    // The whole period, as the shell writes it (`syncPeriodWithUrl`) — this rewrite replaces the
    // query outright, so leaving out `range` would erase the shell's.
    for (const [k, v] of Object.entries(periodLinkParams())) p.set(k, v);
    if (search.trim()) p.set("q", search.trim());
    // Only the non-default half of the sort is worth carrying: `sort` when it isn't date, and
    // `dir` when it isn't that column's own default — so the plain newest-first view still
    // produces a clean URL, and `?sort=amount` alone means "amount, the useful way round".
    if (sortKey !== "date") p.set("sort", sortKey);
    if (sortDir !== DEFAULT_DIR[sortKey]) p.set("dir", sortDir);
    const base = router.path.split("?")[0];
    const qs = p.toString();
    history.replaceState(null, "", `#${base}${qs ? "?" + qs : ""}`);
  }

  // Follow the URL's account, not just the one this page was opened with.
  //
  // `App.svelte` keys the active page on the path *without* its query and remounts with
  // `{#key activePath}` (see `queryParams`'s doc in the router), so navigating from
  // `?account=19` to `?account=4` — which is what the side panel does — never tears this
  // component down. Seeding `accountId` from the param once at setup therefore left the page
  // showing the account it was first opened with while the URL said otherwise.
  //
  // Only `router.path` is a dependency: `accountId` is read and written inside `untrack`
  // because `syncUrl` writes the URL with `replaceState` (no `hashchange`, so `router.path`
  // holds the last *navigated* value). Tracking `accountId` would make this effect re-run on
  // an in-page account change, read the stale URL, and put the old account straight back.
  $effect(() => {
    const query = queryParams();
    const fromUrl = num(query.get("account")) ?? "";
    untrack(() => {
      cashflowOnly = query.get("cashflow") === "1";
      if (cashflowOnly || query.has("cashflow_account")) filters.includeExcludedFromCashflow = query.get("include_excluded") === "1";
      cashflowAccountId = num(query.get("cashflow_account")) ?? "";
      if (fromUrl === accountId) return;
      accountId = fromUrl;
      // The same widening a fresh deep-link does, so switching accounts shows what opening
      // that account's URL directly would have: an account's history is usually older than
      // whatever window happened to be selected.
      if (fromUrl !== "") {
        filters.range = "all";
        filters.custom = null;
      }
    });
  });

  // Keep the shareable URL in step with every filter.
  $effect(() => {
    void [categoryId, accountId, cashflowOnly, cashflowAccountId, typeFilter, filters.includeExcludedFromCashflow, filters.custom?.from, filters.custom?.to, search, sortKey, sortDir];
    syncUrl();
  });

  // A change to what the list shows clears the selection, which could otherwise act on rows the
  // user can no longer see. (A same-filter reload, e.g. after a save, isn't a change.)
  let prevFilterSig: string | null = null;
  $effect(() => {
    const sig = `${accountId}|${cashflowOnly}|${cashflowAccountId}|${categoryId}|${typeFilter}|${searchQuery}|${filters.includeExcludedFromCashflow}|${filters.range}|${filters.custom?.from}|${filters.custom?.to}|${sortKey}|${sortDir}`;
    if (prevFilterSig != null && sig !== prevFilterSig && untrack(() => selected.size > 0)) clearSelection();
    prevFilterSig = sig;
  });

  // ---- Phone layout ---------------------------------------------------------------------
  // Below this width the list stops being a table. Measured on the page itself rather than read
  // from the window, because the page's width is what decides whether three columns fit — with
  // the accounts panel docked, a 768px tablet leaves it narrower than a phone. A phone is
  // compact whatever its page measures, so the first paint is already right.
  const COMPACT_MAX = 576;
  const phoneQuery = typeof matchMedia === "function" ? matchMedia("(max-width: 720px)") : null;
  let pageEl = $state<HTMLElement | null>(null);
  let compact = $state(phoneQuery?.matches ?? false);
  $effect(() => {
    const el = pageEl;
    if (!el) return;
    const measure = (w: number) => (compact = (phoneQuery?.matches ?? false) || w <= COMPACT_MAX);
    const ro = new ResizeObserver(([entry]) => measure(entry.contentRect.width));
    ro.observe(el);
    measure(el.getBoundingClientRect().width);
    return () => ro.disconnect();
  });

  // ---- Searching on a phone -------------------------------------------------------------
  // While the dock's search field has focus, the screen is the list and the field: the tab bar
  // and the dock's other buttons step aside, and the field sits directly on the keyboard.
  //
  // The keyboard is why this needs script. It shrinks the *visual* viewport, but a fixed element
  // is placed against the *layout* viewport, which iOS leaves full height — so a dock anchored to
  // the bottom ends up behind the keyboard, and the tab bar (anchored by `dvh`) gets carried up
  // above it. `visualViewport` is the one measure of what is actually visible; its bottom edge,
  // in layout-viewport coordinates, is published as `--vv-bottom` for the dock to sit on.
  let searchFocused = $state(false);
  const searchingOnPhone = $derived(searchFocused && compact);
  $effect(() => {
    if (!searchingOnPhone) return;
    const root = document.documentElement;
    root.classList.add("phone-searching");
    const vv = window.visualViewport;
    const place = () => {
      const bottom = vv ? vv.offsetTop + vv.height : window.innerHeight;
      root.style.setProperty("--vv-bottom", `${bottom}px`);
    };
    place();
    vv?.addEventListener("resize", place);
    vv?.addEventListener("scroll", place);
    return () => {
      root.classList.remove("phone-searching");
      root.style.removeProperty("--vv-bottom");
      vv?.removeEventListener("resize", place);
      vv?.removeEventListener("scroll", place);
    };
  });

  // What the phone layout opens instead of a popover, a menu and a row of buttons: each is a
  // sheet that rises from the bottom, because that is where the thumb already is.
  let showFilterSheet = $state(false);
  let showMoreSheet = $state(false);
  // Select mode, as in Mail and Photos: checkboxes exist only while it is on, instead of
  // spending 44px of every row's width on a control used a few times a month.
  let selecting = $state(false);
  // The one row whose swipe actions are showing.
  let openSwipe = $state<number | null>(null);
  // A transaction opened from its row. By id, so the sheet shows the row as it is after a save
  // reloads the list rather than the copy it was opened with.
  let detailId = $state<number | null>(null);
  let detailOpen = $state(false);
  const detailTx = $derived(detailId === null ? null : (txns.find((t) => t.id === detailId) ?? null));
  let deleting = $state<Tx | null>(null);
  let deletingOpen = $state(false);
  let deleteBusy = $state(false);

  function openDetail(t: Tx) {
    openSwipe = null;
    detailId = t.id;
    detailOpen = true;
  }
  function askDelete(t: Tx) {
    openSwipe = null;
    deleting = t;
    deletingOpen = true;
  }
  async function confirmDeleteOne() {
    const t = deleting;
    if (!t) return;
    deleteBusy = true;
    error = null;
    const { error: e } = await api.DELETE("/api/transactions/{id}", { params: { path: { id: t.id } } });
    deleteBusy = false;
    deletingOpen = false;
    if (e) {
      error = "Failed to delete the transaction.";
      return;
    }
    detailOpen = false;
    detailId = null;
    selected = new Set([...selected].filter((id) => id !== t.id));
    await loadTx({ keep: true });
  }
  function endSelecting() {
    selecting = false;
    clearSelection();
  }

  // ---- Filter panel: account/category/type tucked behind one "Filter" button + popover,
  // matching the reference's search-bar + Filter-button layout. ----
  let showFilterPanel = $state(false);
  let filterPanelEl = $state<HTMLElement | null>(null);
  let filterBtnEl = $state<HTMLElement | null>(null);
  const hasIcon = (name: string | null | undefined): name is keyof typeof ICONS =>
    !!name && name in ICONS;

  // The removable filter "chips" shown under the search bar — one per active filter, each with
  // its own clear action. Mirrors the reference's start_date/end_date/categories/… badge row.
  type Chip = { key: string; icon?: keyof typeof ICONS; label: string; clear: () => void };
  const activeChips = $derived.by<Chip[]>(() => {
    const chips: Chip[] = [];
    if (cashflowOnly)
      chips.push({ key: "cashflow", label: "Cashflow only", clear: () => {
        cashflowOnly = false;
        cashflowAccountId = "";
      } });
    if (cashflowAccountId !== "")
      chips.push({ key: "cashflow_account", label: `To/from ${accountName.get(cashflowAccountId) ?? "account"}`, clear: () => (cashflowAccountId = "") });
    if (filters.custom) {
      const { from, to } = filters.custom;
      chips.push({ key: "start", icon: "calendar", label: `on or after ${from}`, clear: () => (filters.custom = null) });
      chips.push({ key: "end", icon: "calendar", label: `on or before ${to}`, clear: () => (filters.custom = null) });
    }
    if (categoryId !== "")
      // Qualified, so a nested "Power" chip says which branch it filtered to.
      chips.push({
        key: "category",
        label: categoryId === "none" ? "Uncategorised" : qualifiedName(categories, categoryId) || "Category",
        clear: () => (categoryId = ""),
      });
    if (accountId !== "")
      chips.push({ key: "account", label: accountName.get(accountId) ?? "Account", clear: () => (accountId = "") });
    if (typeFilter)
      chips.push({ key: "type", label: typeFilter === "income" ? "Income" : "Expense", clear: () => (typeFilter = "") });
    if (search.trim())
      chips.push({ key: "q", icon: "search", label: `"${search.trim()}"`, clear: () => (search = "") });
    return chips;
  });
  // The search text has a box of its own, so it is not one of the "filters" the button counts.
  const filterCount = $derived(activeChips.filter((c) => c.key !== "q").length + (grouped ? 0 : 1));
  function resetFilters() {
    cashflowOnly = false;
    cashflowAccountId = "";
    filters.custom = null;
    categoryId = "";
    accountId = "";
    typeFilter = "";
    sortKey = "date";
    sortDir = DEFAULT_DIR.date;
  }
  $effect(() => {
    if (!showFilterPanel) return;
    function onDocClick(e: MouseEvent) {
      const target = e.target as Node;
      if (filterPanelEl?.contains(target) || filterBtnEl?.contains(target)) return;
      showFilterPanel = false;
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") showFilterPanel = false;
    }
    document.addEventListener("click", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("click", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  });

  // ---- "…" header menu: shortcuts to the categorisation pages the reference exposes here
  // (rules/categories/merchants) — no CSV import feature exists yet, so that item is omitted
  // rather than added as a dead link. ----
  let showActionMenu = $state(false);
  let actionMenuEl = $state<HTMLElement | null>(null);
  let actionBtnEl = $state<HTMLElement | null>(null);
  $effect(() => {
    if (!showActionMenu) return;
    function onDocClick(e: MouseEvent) {
      const target = e.target as Node;
      if (actionMenuEl?.contains(target) || actionBtnEl?.contains(target)) return;
      showActionMenu = false;
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") showActionMenu = false;
    }
    document.addEventListener("click", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("click", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  });

  async function loadRefs() {
    const [a, c, m] = await Promise.all([
      api.GET("/api/accounts", {}),
      api.GET("/api/categories", {}),
      api.GET("/api/merchants", {}),
    ]);
    accounts = a.data ?? [];
    categories = c.data ?? [];
    merchants = m.data ?? [];
    if (accounts.length && !form.account_id) form.account_id = accounts[0].id;
  }

  /**
   * An account's manual valuations, shown as rows in its history so a balance somebody set by
   * hand is visible where they'd look for it — and so a back-dated one is obvious.
   *
   * Only in the single-account view: a valuation is a level for *one* account, and interleaving
   * levels from six of them into a movement stream says nothing. Only `manual` by default,
   * because a linked account gains a synced row every day and would bury its own history.
   */
  async function loadValuations() {
    if (accountId === "") {
      valuations = [];
      return;
    }
    const { data } = await api.GET("/api/accounts/{id}/valuations", {
      params: {
        path: { id: Number(accountId) },
        query: onlyMyValues ? { source: "manual", limit: 500 } : { limit: 500 },
      },
    });
    valuations = data ?? [];
  }

  // Rows per request. Big enough that a phone screen never sees the end of a page, small enough
  // that the first one is quick on a long history.
  const PAGE_SIZE = 100;

  /** The filters, search and sort as the feed and summary endpoints take them. */
  function feedFilters(): Record<string, unknown> {
    const { from, to } = activeRange();
    const query: Record<string, unknown> = { from, to, include_excluded_from_cashflow: filters.includeExcludedFromCashflow };
    if (cashflowOnly && cashflowAccountId === "") query.cashflow_categories_only = true;
    if (cashflowAccountId !== "") query.cashflow_account_id = cashflowAccountId;
    if (accountId !== "") query.account_id = accountId;
    // The server takes in the category's whole subtree, as the reports roll it up.
    if (categoryId === "none") query.uncategorized = true;
    else if (categoryId !== "") query.category_id = categoryId;
    if (typeFilter) query.flow = typeFilter;
    if (searchQuery) query.search = searchQuery;
    return query;
  }

  function mergeDays(days: Schemas["DayTotal"][], into: Map<string, { count: number; net: number }>) {
    for (const d of days) into.set(d.date, { count: d.count, net: d.net_minor });
    return into;
  }

  // Only the newest request may write: a slow reply for "Pa" must not land over the one for
  // "Pak". Bumped by every reload; a load that finds it moved on discards what it fetched.
  let generation = 0;
  let inflight: AbortController | null = null;

  /**
   * Load the list from the top. After an edit (`keep`), as many rows as were already loaded, so
   * saving a row a few hundred down neither collapses the list nor loses the reader's place.
   */
  async function loadTx({ keep = false }: { keep?: boolean } = {}) {
    inflight?.abort();
    const ctrl = new AbortController();
    inflight = ctrl;
    const gen = ++generation;
    const want = keep ? Math.max(PAGE_SIZE, untrack(() => txns.length)) : PAGE_SIZE;
    const filter = untrack(feedFilters);
    const order = { sort: untrack(() => sortKey), dir: untrack(() => sortDir) };
    loading = true;
    error = null;
    // Settled either way here, so an abort while the pages are loading is not also an unhandled
    // rejection from this request.
    const summaryReq = api
      .GET("/api/transactions/summary", { params: { query: filter }, signal: ctrl.signal })
      .catch(() => ({ data: undefined }));
    const rows: Tx[] = [];
    const days = new Map<string, { count: number; net: number }>();
    let cursor: string | null = null;
    let failed = false;
    try {
      do {
        const { data, error: e }: { data?: Schemas["TxPage"]; error?: unknown } = await api.GET("/api/transactions/feed", {
          params: { query: { ...filter, ...order, limit: Math.min(500, want - rows.length), ...(cursor ? { cursor } : {}) } },
          signal: ctrl.signal,
        });
        if (e || !data) {
          failed = true;
          break;
        }
        rows.push(...data.items);
        mergeDays(data.days, days);
        cursor = data.next_cursor ?? null;
      } while (cursor && rows.length < want);
      const { data: sum } = await summaryReq;
      if (gen !== generation) return;
      txns = rows;
      shown = order;
      dayTotals = days;
      nextCursor = failed ? null : cursor;
      if (sum) summary = { count: sum.count, income: sum.income_minor, expenses: sum.expenses_minor };
      if (failed) error = "Failed to load transactions.";
    } catch (err) {
      // An abort is a newer load taking over, not a failure.
      if (ctrl.signal.aborted) return;
      throw err;
    } finally {
      if (gen === generation) loading = false;
    }
  }

  /** Append the next page. A no-op while one is already on its way or the list is exhausted. */
  async function loadMore() {
    const cursor = nextCursor;
    if (!cursor || loadingMore || loading) return;
    const gen = generation;
    loadingMore = true;
    const { data, error: e } = await api.GET("/api/transactions/feed", {
      params: { query: { ...feedFilters(), ...shown, limit: PAGE_SIZE, cursor } },
      signal: inflight?.signal,
    }).catch(() => ({ data: undefined, error: true }));
    loadingMore = false;
    if (gen !== generation) return;
    if (e || !data) {
      error = "Failed to load more transactions.";
      nextCursor = null;
      return;
    }
    const seen = new Set(txns.map((t) => t.id));
    txns = [...txns, ...data.items.filter((t) => !seen.has(t.id))];
    dayTotals = mergeDays(data.days, new Map(dayTotals));
    nextCursor = data.next_cursor ?? null;
  }

  onMount(async () => {
    await Promise.all([loadRefs(), ensurePeopleLoaded()]);
  });
  $effect(() => {
    // Everything the server filters or orders by.
    void [accountId, cashflowOnly, cashflowAccountId, categoryId, typeFilter, searchQuery, sortKey, sortDir];
    void [filters.includeExcludedFromCashflow, filters.range, filters.custom];
    untrack(() => loadTx());
  });
  // Separate from `loadTx`: valuations are not date-filtered server-side (there are few once
  // `source=manual` applies), so `visibleValuations` windows them client-side and only the
  // account or the source toggle needs a refetch.
  $effect(() => {
    accountId;
    onlyMyValues;
    loadValuations();
  });

  // Infinite scroll: a marker under the last row, watched against the viewport with a screen's
  // worth of margin so the next page is usually in before the reader reaches the end. Whether it
  // is in range is state rather than a one-shot callback, because an observer only fires on a
  // *change* — a page too short to push the marker back out of range would otherwise stall.
  let sentinelEl = $state<HTMLElement | null>(null);
  let sentinelNear = $state(false);
  $effect(() => {
    const el = sentinelEl;
    if (!el) return;
    const io = new IntersectionObserver(([entry]) => (sentinelNear = entry.isIntersecting), {
      rootMargin: "0px 0px 1200px 0px",
    });
    io.observe(el);
    return () => io.disconnect();
  });

  // A `?tx=` deep link names a row that may be far down the list: keep paging until it has
  // loaded, then flash-scroll it into view. Bounded, so a link to a row the filters exclude
  // stops after a few thousand rows instead of walking the whole history.
  const HUNT_MAX_PAGES = 20;
  let huntPages = 0;
  let didScroll = $state(false);
  const hunting = $derived(
    highlightId != null && !didScroll && !loading && !txns.some((t) => t.id === highlightId) && huntPages < HUNT_MAX_PAGES,
  );
  $effect(() => {
    if (!nextCursor || loadingMore || loading) return;
    if (!(sentinelNear || hunting)) return;
    if (hunting) huntPages++;
    untrack(() => loadMore());
  });
  $effect(() => {
    void historyRows.length; // re-run once the target row has rendered
    if (highlightId == null || didScroll) return;
    const el = document.getElementById(`tx-${highlightId}`);
    if (!el) return;
    didScroll = true;
    requestAnimationFrame(() => el.scrollIntoView({ block: "center", behavior: "smooth" }));
  });

  async function addTx() {
    const amount = Math.round(parseFloat(form.amount) * 100);
    if (!form.account_id || isNaN(amount)) {
      error = "Account and a numeric amount are required.";
      return;
    }
    const { error: e } = await api.POST("/api/transactions", {
      body: {
        account_id: form.account_id,
        posted_at: form.posted_at,
        amount_minor: amount,
        description: form.description,
        category_id: form.category_id === "" ? null : form.category_id,
        merchant_id: form.merchant_id === "" ? null : form.merchant_id,
        exclude_from_cashflow: form.exclude_from_cashflow,
      },
    });
    if (e) {
      error = "Failed to add transaction.";
      return;
    }
    form.amount = "";
    form.description = "";
    showAdd = false;
    loadTx();
  }

  // Save a transaction, preserving every field except the patched ones — so editing
  // the category inline doesn't wipe the merchant, and vice versa.
  async function saveTx(t: Tx, patch: Partial<Schemas["SaveTransaction"]>) {
    await api.PUT("/api/transactions/{id}", {
      params: { path: { id: t.id } },
      body: {
        account_id: t.account_id,
        // The stored value is a plain `YYYY-MM-DD` for anything entered here, but a full
        // RFC-3339 datetime for a provider-imported row (Akahu reports `2026-01-05T09:30:00+00:00`,
        // and the importer stores it verbatim). `SaveTransaction::posted_at` is a date, so
        // restating the raw value would 422 an inline category edit on every imported row —
        // and this is a fire-and-forget PUT, so the edit would just silently not stick.
        // Truncating loses nothing: every reader — the groupings just above, the report
        // loaders, SQLite's own `date()` in the list filter — already uses the first ten
        // characters and nothing anywhere reads the time.
        posted_at: t.posted_at.slice(0, 10),
        amount_minor: t.amount_minor,
        currency_code: t.currency_code,
        description: t.description,
        merchant: t.merchant,
        merchant_id: t.merchant_id,
        notes: t.notes,
        category_id: t.category_id,
        exclude_from_cashflow: t.exclude_from_cashflow,
        counterparty_account_id: t.counterparty_account_id,
        // Every field the row already has must be restated: this is a full-replace PUT, so
        // anything omitted is cleared. `ownership` especially — an omitted attribution
        // override reads as "follow the account", which would quietly undo a hand-set one
        // every time an unrelated inline edit was made.
        ownership: t.ownership,
        ...patch,
      },
    });
    loadTx({ keep: true });
  }

  const setCategory = (t: Tx, cat: number | "") =>
    saveTx(t, { category_id: cat === "" ? null : cat });

  /** Attribute one transaction from its row. `inherit` drops the override. */
  const setOwner = (t: Tx, key: string) =>
    saveTx(t, { ownership: key === "inherit" ? null : ownershipFromKey(key) });

  // ---- Bulk selection & actions ----
  // Selected transaction ids. Reassigned (never mutated in place) on every change so
  // Svelte's reactivity picks it up — a plain Set isn't deeply reactive. Selection is by
  // id, so it survives scrolling and a post-save reload.
  let selected = $state<Set<number>>(new Set());
  let bulkBusy = $state(false);
  let confirmingDelete = $state(false);

  // "All" is every *loaded* row: the rest of the list has not been fetched, so it has no ids to
  // select. Scrolling further and selecting again takes in the newly loaded rows.
  const allSelected = $derived(txns.length > 0 && txns.every((t) => selected.has(t.id)));
  const someSelected = $derived(selected.size > 0 && !allSelected);

  function toggleOne(id: number, on: boolean) {
    const next = new Set(selected);
    if (on) next.add(id);
    else next.delete(id);
    selected = next;
  }
  function toggleAll() {
    selected = allSelected ? new Set() : new Set(txns.map((t) => t.id));
  }
  function clearSelection() {
    selected = new Set();
    confirmingDelete = false;
  }

  async function runBulk(call: () => Promise<{ error?: unknown }>) {
    if (selected.size === 0) return;
    bulkBusy = true;
    error = null;
    const { error: e } = await call();
    bulkBusy = false;
    if (e) {
      error = "Bulk action failed.";
      return;
    }
    clearSelection();
    await loadTx({ keep: true });
  }

  const bulkPatch = (patch: Partial<Schemas["BulkUpdate"]>) =>
    runBulk(() =>
      api.POST("/api/transactions/bulk-update", { body: { ids: [...selected], ...patch } }),
    );
  const bulkDelete = () =>
    runBulk(() => api.POST("/api/transactions/bulk-delete", { body: { ids: [...selected] } }));

  // The category/merchant bulk pickers apply on change, then snap back to their placeholder
  // (the empty option) so they read as an action, not a persistent selection.
  function onBulkCategory(e: Event & { currentTarget: HTMLSelectElement }) {
    const v = e.currentTarget.value;
    e.currentTarget.value = "";
    if (v === "") return;
    bulkPatch({ category_id: v === "__clear__" ? null : Number(v) });
  }
  function onBulkMerchant(e: Event & { currentTarget: HTMLSelectElement }) {
    const v = e.currentTarget.value;
    e.currentTarget.value = "";
    if (v === "") return;
    bulkPatch({ merchant_id: v === "__clear__" ? null : Number(v) });
  }
  /**
   * Say which account the selected rows' money went to or came from.
   *
   * Bulk rather than an inline picker per row, and deliberately so: this is how a year of
   * already-imported history gets attributed in one pass, which a rule cannot do — a rule only
   * ever sees what arrives after it exists.
   */
  function onBulkCounterparty(e: Event & { currentTarget: HTMLSelectElement }) {
    const v = e.currentTarget.value;
    e.currentTarget.value = "";
    if (v === "") return;
    bulkPatch({ counterparty_account_id: v === "__clear__" ? null : Number(v) });
  }
  /**
   * Attribute the selection. `inherit` sends an explicit `null`, which the API reads as
   * "drop the override" — distinct from omitting the field, which leaves it untouched.
   * Selecting a single row and using this is also how one transaction gets overridden;
   * the row itself stays a read-only chip rather than growing a third inline picker.
   */
  function onBulkOwner(e: Event & { currentTarget: HTMLSelectElement }) {
    const v = e.currentTarget.value;
    e.currentTarget.value = "";
    if (v === "") return;
    bulkPatch({ ownership: v === "inherit" ? null : ownershipFromKey(v) });
  }
</script>

<div class="tx-page" class:compact bind:this={pageEl}>
<!-- On a phone the shell's bar already names the page, and a second "Transactions" with its own
     row of buttons under it was 130px of screen spent before the first transaction. Still in the
     document, for a screen reader's heading list. -->
{#if compact}
  <h1 class="sr-only">Transactions</h1>
{:else}
<div class="row spread wrap" style="margin-bottom:14px;gap:10px">
  <h1 style="font-size:20px;font-weight:500">Transactions</h1>
  <div class="row" style="gap:8px">
    <div class="menu-wrap">
      <button
        type="button"
        class="btn btn-sm icon-btn"
        bind:this={actionBtnEl}
        onclick={() => (showActionMenu = !showActionMenu)}
        aria-expanded={showActionMenu}
        aria-label="More actions"
        title="More actions"
      >
        <Icon name="more-horizontal" size={16} />
      </button>
      {#if showActionMenu}
        <div class="action-menu" bind:this={actionMenuEl}>
          <a href="#/settings/rules" class="action-item">Edit rules</a>
          <a href="#/settings/categories" class="action-item">Edit categories</a>
          <a href="#/settings/merchants" class="action-item">Edit merchants</a>
        </div>
      {/if}
    </div>
    <a class="btn btn-sm import-btn" href="#/settings/import" title="Import">
      <Icon name="download" size={16} />
      Import
    </a>
    {#if accountId !== "" && unitsPanel === null}
      <!-- Where you already are when you decide to correct a balance. Omitted for an account
           with a panel: valuations live in its Valuations tab, and two entry points for one
           number is how they drift. -->
      <button class="btn btn-sm" onclick={() => (showValuation = !showValuation)}>
        {showValuation ? "Close" : "Set value"}
      </button>
    {/if}
    <button class="btn btn-primary btn-sm new-tx-btn" onclick={() => (showAdd = !showAdd)}>
      {#if showAdd}Close{:else}<Icon name="plus" size={16} />New transaction{/if}
    </button>
  </div>
</div>
{/if}

{#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}

{#if unitsPanel !== null && accountId !== ""}
  <!-- The account's actual subject matter, above its ledger: units, how they changed, and what
       one is worth. Keyed on the account so switching accounts rebuilds it rather than leaving
       the previous account's tab and fetched rows in place. -->
  <section style="margin-bottom:14px">
    {#key accountId}
      {#if unitsPanel === "equity"}
        <EquityPanel
          accountId={Number(accountId)}
          onchange={() => {
            loadValuations();
            loadTx();
          }}
        />
      {:else}
        <BrokeragePanel
          accountId={Number(accountId)}
          importable={accountKind.get(Number(accountId)) === "brokerage"}
          onchange={() => {
            loadValuations();
            loadTx();
          }}
        />
      {/if}
    {/key}
  </section>
{/if}

<!-- `unitsPanel === null` again, not just on the button: the flag survives an account
     change, so a panel account switched to while the form was open would render both. -->
{#if showValuation && accountId !== "" && unitsPanel === null}
  <section class="card" style="margin-bottom:14px">
    <ValuationPanel
      accountId={Number(accountId)}
      accountClass={accountClass.get(Number(accountId)) ?? "asset"}
      currency={statCurrency}
      hasTransactions={txns.length > 0}
      onchange={() => {
        loadValuations();
        loadTx();
      }}
    />
  </section>
{/if}

{#snippet addFields()}
    <div class="grid" style="grid-template-columns:repeat(auto-fit,minmax(150px,1fr))">
      <label class="field">Account
        <select class="select" bind:value={form.account_id}>
          {#each accounts as a}<option value={a.id}>{a.name}</option>{/each}
        </select>
      </label>
      <label class="field">Date
        <input class="input" type="date" bind:value={form.posted_at} />
      </label>
      <label class="field">Amount (− for spend)
        <input class="input tabular" placeholder="-12.50" bind:value={form.amount} />
      </label>
      <label class="field">Description
        <input class="input" bind:value={form.description} />
      </label>
      <label class="field">Category
        <select class="select" bind:value={form.category_id}>
          <option value="">— none —</option>
          {#each categoryOptions(categories) as o}<option value={o.id}>{o.label}</option>{/each}
        </select>
      </label>
      <label class="field">Merchant
        <select class="select" bind:value={form.merchant_id}>
          <option value="">— none —</option>
          {#each merchants as m}<option value={m.id}>{m.name}</option>{/each}
        </select>
      </label>
    </div>
{/snippet}

{#if showAdd && !compact}
  <section class="card" style="margin-bottom:14px">
    {@render addFields()}
    <div class="row spread" style="margin-top:12px">
      <label class="switch">
        <input type="checkbox" bind:checked={form.exclude_from_cashflow} /><span class="track"></span>
        <span>Exclude From Cashflow</span>
      </label>
      <button class="btn btn-primary" onclick={addTx}>Save transaction</button>
    </div>
  </section>
{/if}

{#snippet filterFields()}
  <label class="field">Account
    <select class="select" aria-label="Filter by account" bind:value={accountId}>
      <option value="">All accounts</option>
      {#each accounts as a}<option value={a.id}>{a.name}</option>{/each}
    </select>
  </label>
  <label class="field">Category
    <select class="select" aria-label="Filter by category" bind:value={categoryId}>
      <option value="">All categories</option>
      <!-- Above the list, not filed in it alphabetically: it selects the absence of a
           category rather than one of them, and it's the filter you reach for when
           tidying up after an import. -->
      <option value="none">Uncategorised</option>
      {#each categoryOptions(categories) as o}<option value={o.id}>{o.label}</option>{/each}
    </select>
  </label>
  <label class="field">Type
    <select class="select" aria-label="Filter by type" bind:value={typeFilter}>
      <option value="">All types</option>
      <option value="income">Income</option>
      <option value="expense">Outgoings</option>
    </select>
  </label>
{/snippet}

{#if compact && !selecting}
  <!-- Search, Filter and New float at the bottom, over the tab bar's edge: the thumb's end of the
       screen, where the controls used most are reachable one-handed. -->
  <div class="dock" class:searching={searchingOnPhone}>
    <div class="search-box grow">
      <Icon name="search" size={18} />
      <input
        class="search-input"
        type="search"
        enterkeyhint="search"
        placeholder="Search"
        aria-label="Search transactions"
        bind:value={search}
        onfocus={() => (searchFocused = true)}
        onblur={() => (searchFocused = false)}
        onkeydown={(e) => {
          // The keyboard's Search key: the results are already showing, so it puts the
          // keyboard away to read them.
          if (e.key === "Enter") e.currentTarget.blur();
        }}
      />
    </div>
    {#if !searchingOnPhone}
    <button
      type="button"
      class="tb-btn"
      class:on={filterCount > 0}
      aria-label="Filter"
      title={filterCount > 0 ? `${filterCount} active` : "Filter"}
      onclick={() => (showFilterSheet = true)}
    >
      <Icon name="list-filter" size={18} />
      {#if filterCount > 0}<span class="tb-badge tabular" aria-hidden="true">{filterCount}</span>{/if}
    </button>
    <button
      type="button"
      class="tb-btn primary"
      aria-label="New transaction"
      onclick={() => {
        error = null;
        showAdd = true;
      }}
    >
      <Icon name="plus" size={22} />
    </button>
    {/if}
  </div>
{/if}

{#if !compact && !(loading && txns.length === 0)}
  <section class="card statcard">
    <div class="statbar">
      <div class="stat">
        <span class="label">Total transactions</span>
        <span class="value tabular">{summary.count}</span>
      </div>
      <div class="stat">
        <span class="label">Income</span>
        <span class="value tabular">{formatMoney(summary.income, statCurrency)}</span>
      </div>
      <div class="stat">
        <span class="label">Expenses</span>
        <span class="value tabular">{formatMoney(Math.abs(summary.expenses), statCurrency)}</span>
      </div>
    </div>
  </section>
{/if}


<section class="card list-card">
  {#if compact && selecting}
    <div class="select-bar">
      <button type="button" class="link-btn" onclick={toggleAll}>{allSelected ? "Deselect all" : "Select all"}</button>
      <span class="small faint tabular">{selected.size} selected</span>
      <button type="button" class="link-btn strong" onclick={endSelecting}>Done</button>
    </div>
  {:else if !compact}
  <div class="row toolbar">
    <div class="search-box grow">
      <Icon name="search" size={18} />
      <input
        class="search-input"
        type="search"
        enterkeyhint="search"
        placeholder={compact ? "Search" : "Search transactions ..."}
        aria-label="Search transactions"
        bind:value={search}
      />
    </div>
    <div class="filter-wrap">
      <button
        type="button"
        class="btn"
        bind:this={filterBtnEl}
        onclick={() => (showFilterPanel = !showFilterPanel)}
        aria-expanded={showFilterPanel}
      >
        <Icon name="list-filter" size={16} />
        Filter
      </button>
      {#if showFilterPanel}
        <div class="filter-panel" bind:this={filterPanelEl}>
          {@render filterFields()}
          <label class="switch pop-switch" title="Include transactions marked Exclude From Cashflow">
            <input type="checkbox" bind:checked={filters.includeExcludedFromCashflow} />
            <span class="track"></span>
            <span>Forcibly Include All</span>
          </label>
        </div>
      {/if}
    </div>
  </div>
  {/if}

  {#if activeChips.length > 0}
    <ul class="chip-row">
      {#each activeChips as chip (chip.key)}
        <li class="chip">
          {#if chip.icon}<Icon name={chip.icon} size={16} />{/if}
          <span class="chip-label">{chip.label}</span>
          <button type="button" class="chip-x" aria-label="Remove filter" onclick={chip.clear}>
            <Icon name="x" size={16} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if accountId !== ""}
    <!-- With the filters, not appended under the rows: it is a filter, and the rows live in a
         horizontally-scrolling container where a control never settles under the pointer.
         Rendered on the strength of the account alone rather than of what has loaded, so it
         isn't absent exactly when someone wants it — on an account showing nothing. -->
    <label class="only-mine small faint">
      <input type="checkbox" bind:checked={onlyMyValues} />
      Only show values I set by hand
    </label>
  {/if}

  {#if loading && txns.length === 0}
    <div class="row" style="justify-content:center;padding:30px"><span class="spinner"></span></div>
  {:else if historyRows.length === 0}
    <!-- `historyRows`, not `txns`: an account can have no transactions and still have
         a history worth showing. A property or a loan whose balance is only ever recorded as a
         valuation would otherwise say "No transactions." over the top of its own history. -->
    <div class="empty">Nothing to show.</div>
  {:else}
    <!-- One row style for every sort order — re-sorting only ever toggles the day-group
         headers on/off (they only make sense over the default newest-first date order,
         since a header assumes consecutive rows share a day), never the row styling itself.
         Fixed-width pieces (avatar, category pill, amount, delete) can add up to more than a
         narrow phone screen, so this scrolls horizontally rather than crushing the
         description to zero width. -->
    <div class="tx-scroll scroll-x">
    {#if !compact}
    <div class="tx-head">
      <div class="th-tx">
        <span class="tx-check">
          <input
            type="checkbox"
            aria-label="Select all transactions"
            title={allSelected ? "Clear selection" : "Select all"}
            checked={allSelected}
            indeterminate={someSelected}
            onchange={toggleAll}
          />
        </span>
        <!-- Date shares the transaction column because that is where a date is rendered: in
             the day heading when grouped, on the row's sub-line when not. It has no cell of
             its own to head. -->
        {@render sortHeader("description", "transaction", "")}
        {@render sortHeader("date", "date", "th-date")}
      </div>
      {@render sortHeader("category", "Category label", "th-cat")}
      {@render sortHeader("amount", "Amount", "th-amt")}
    </div>
    {/if}
    <div class="tx-list" class:grouped>
      {#if grouped}
        {#each renderGroups as g (g.dateKey)}
          {@const day = dayTotals.get(g.dateKey)}
          {@const txRows = g.rows.flatMap((r) => (r.kind === "tx" ? [r.tx] : []))}
          <div class="day-group">
            <div class="day-head">
              <div class="day-head-left">
                <!-- `[].every(...)` is `true`, so a day holding only a valuation would render a
                     ticked box that selects nothing. No transactions, no checkbox. -->
                {#if txRows.length > 0 && (!compact || selecting)}
                  <span class="tx-check">
                    <input
                      type="checkbox"
                      aria-label="Select this day's transactions"
                      checked={txRows.every((t) => selected.has(t.id))}
                      onchange={(e) => {
                        const on = e.currentTarget.checked;
                        const next = new Set(selected);
                        for (const t of txRows) on ? next.add(t.id) : next.delete(t.id);
                        selected = next;
                      }}
                    />
                  </span>
                {/if}
                <span class="day-date">
                  {formatDateLong(g.dateKey)}{day ? ` · ${day.count}` : ""}
                </span>
              </div>
              <!-- A day's net is a sum of movements. A level is not one, so a day that holds
                   only a valuation states no total rather than claiming $0.00. -->
              {#if day}
                <span class="day-total tabular" class:pos={day.net >= 0}>
                  {formatMoney(day.net, statCurrency)}
                </span>
              {/if}
            </div>
            <div class="day-rows">
              {#each g.rows as r (r.key)}
                {#if r.kind === "tx"}{@render row(r.tx)}{:else}{@render valuationRow(r.val)}{/if}
              {/each}
            </div>
          </div>
        {/each}
      {:else}
        {#each historyRows as r (r.key)}
          {#if r.kind === "tx"}{@render row(r.tx)}{:else}{@render valuationRow(r.val)}{/if}
        {/each}
      {/if}
      {#if sortKey !== "date" && visibleValuations.length > 0}
        <div class="small faint" style="padding:10px 16px">
          {visibleValuations.length} value {visibleValuations.length === 1 ? "update" : "updates"}
          hidden — sort by date to see {visibleValuations.length === 1 ? "it" : "them"}.
        </div>
      {/if}
    </div>
    </div>

    <!-- A column label that sorts by its column. Not a <table>, so `aria-sort` (which needs a
         real columnheader inside a real table/grid) would be invalid here — the state goes in
         the accessible name instead, which reads correctly wherever the button is announced. -->
    {#snippet sortHeader(key: SortKey, label: string, cls: string)}
      <button
        type="button"
        class="col-label sort-btn {cls}"
        class:active={sortKey === key}
        aria-label={`${label} — ${sortLabel(key)}. Click to sort by ${label}.`}
        onclick={() => setSort(key)}
      >
        {label}
        <span class="caret" aria-hidden="true">{sortKey !== key ? "↕" : sortDir === "asc" ? "▲" : "▼"}</span>
      </button>
    {/snippet}

    <!-- A valuation is a *level*, not a movement: it has no counterparty, no category and no
         +/- delta, so it reads as `= $X` where a transaction reads `+$40.00`, and it carries no
         checkbox because it can never be part of a bulk edit. -->
    {#snippet valuationRow(v: Val)}
      {@const label =
        accountClass.get(v.account_id) === "liability" ? "Balance set" : "Value set"}
      <div class="tx-row val-row">
        <div class="tx-name-cell">
          <span class="tx-check" aria-hidden="true"></span>
          <span class="val-icon" aria-hidden="true">=</span>
          <div class="tx-main">
            <div class="tx-name-row">
              <span class="tx-name">{label}</span>
              <span class="badge">{VALUATION_SOURCE_LABEL[v.source]}</span>
            </div>
            <div class="tx-sub">
              {v.note ? v.note + " • " : ""}{accountName.get(v.account_id) ?? ""} · {formatDate(v.as_of)}
            </div>
          </div>
        </div>
        <div class="cat-cell"></div>
        <span
          class="amt-cell tabular val-amount"
          aria-label="{label} to {formatMoney(v.value_minor, v.currency_code)} on {formatDate(
            v.as_of
          )}"
        >
          = {formatMoney(v.value_minor, v.currency_code)}
        </span>
      </div>
    {/snippet}

    {#snippet row(t: Tx)}
      {#if compact}
        {@render compactRow(t)}
      {:else}
      {@const title = t.description || txName(t) || "—"}
      {@const merchant = merchantName.get(t.merchant_id ?? -1) ?? t.merchant ?? ""}
      {@const cat = t.category_id != null ? catById.get(t.category_id) : null}
      {@const cc = cat
        ? (cat.color ??
          categoryColor({
            rootId: rootIdOf(categories, cat.id),
            depth: depthOf(categories, cat.id),
            dark: resolvedTheme() === "dark",
          }))
        : categoryColor({ rootId: null, depth: 0, dark: resolvedTheme() === "dark" })}
      <div
        id={`tx-${t.id}`}
        class="tx-row"
        class:highlight={t.id === highlightId}
        class:selected={selected.has(t.id)}
      >
        <div class="tx-name-cell">
          <label class="tx-check">
            <input
              type="checkbox"
              aria-label="Select transaction"
              checked={selected.has(t.id)}
              onchange={(e) => toggleOne(t.id, e.currentTarget.checked)}
            />
          </label>
          <span class="avatar">{title.charAt(0).toUpperCase()}</span>
          <div class="tx-main">
            <div class="tx-name-row">
              <span class="ell tx-name">{title}</span>
              {#if t.exclude_from_cashflow}<span class="badge">Exclude From Cashflow</span>{/if}
              {#if t.linked_transaction_id}<span class="badge">⇄ transfer</span>{/if}
              {#if people.list.length > 0}
                {@const owner = ownerOf(t)}
                {#if owner}
                  {@const c = ownershipColor(owner.ownership)}
                  <!-- Faint when it simply follows the account, solid when this transaction
                       was attributed by hand — so an override is visible at a glance. The
                       real <select> sits transparently on top, same as the category pill. -->
                  <span
                    class="owner-chip"
                    class:inherited={owner.inherited}
                    style={c ? `--owner:${c}` : undefined}
                    title={owner.inherited
                      ? "Follows the account's owner — click to attribute this one differently"
                      : `Attributed to ${ownershipLabel(owner.ownership)} on this transaction`}
                  >
                    {ownershipLabel(owner.ownership)}
                    <select
                      class="pill-select"
                      aria-label="Attributed to"
                      value={t.ownership ? ownershipKey(t.ownership) : "inherit"}
                      onchange={(e) => setOwner(t, e.currentTarget.value)}
                    >
                      <!-- Named for what it does, not for a state: there is no
                           "unattributed" — this hands the row back to its account. -->
                      <option value="inherit">Follow the account</option>
                      {#each ownershipOptions() as o (o.key)}
                        <option value={o.key}>{o.label}</option>
                      {/each}
                    </select>
                  </span>
                {/if}
              {/if}
            </div>
            <span class="tx-sub ell">
              {#if merchant}{merchant} • {/if}{accountName.get(t.account_id) ?? "—"}{grouped ? "" : ` · ${formatDate(t.posted_at)}`}
            </span>
          </div>
        </div>
        <div class="cat-cell">
          <div class="cat-pill" style="--c:{cc}">
            {#if hasIcon(cat?.icon)}
              <span class="pill-icon"><Icon name={cat.icon} size={16} /></span>
            {:else if cat?.icon}
              <span class="pill-icon">{cat.icon}</span>
            {/if}
            <span class="ell">{cat?.name ?? "Uncategorised"}</span>
            <select
              class="pill-select"
              aria-label="Category"
              value={t.category_id ?? ""}
              onchange={(e) => setCategory(t, e.currentTarget.value === "" ? "" : Number(e.currentTarget.value))}
            >
              <option value="">— none —</option>
              {#each categoryOptions(categories) as o}<option value={o.id}>{o.label}</option>{/each}
            </select>
          </div>
        </div>
        <span class="amt-cell tabular" class:pos={t.amount_minor >= 0}>
          {formatMoney(t.amount_minor, currencyOf.get(t.account_id) ?? t.currency_code)}
        </span>
      </div>
      {/if}
    {/snippet}

    <!-- The phone's row: a name, an amount, and one quiet line saying where it went. No avatar
         (its letter repeated the name), no pills (the category is a coloured dot and a word),
         no checkbox outside select mode, no inline pickers — those are what the sheet is for,
         and each one was a <select> carrying every category, a thousand times over.
         Swiping left reveals Edit and Delete; a long swipe is Delete. -->
    {#snippet compactRow(t: Tx)}
      {@const title = t.description || txName(t) || "—"}
      {@const merchant = merchantName.get(t.merchant_id ?? -1) ?? t.merchant ?? ""}
      {@const cat = t.category_id != null ? catById.get(t.category_id) : null}
      {@const cc = cat
        ? (cat.color ??
          categoryColor({
            rootId: rootIdOf(categories, cat.id),
            depth: depthOf(categories, cat.id),
            dark: resolvedTheme() === "dark",
          }))
        : categoryColor({ rootId: null, depth: 0, dark: resolvedTheme() === "dark" })}
      {@const money = formatMoney(t.amount_minor, currencyOf.get(t.account_id) ?? t.currency_code)}
      <SwipeRow
        open={openSwipe === t.id && !selecting}
        onopen={() => (openSwipe = t.id)}
        onclose={() => {
          if (openSwipe === t.id) openSwipe = null;
        }}
        onfull={() => askDelete(t)}
      >
        {#snippet actions()}
          <button type="button" class="sw-edit" onclick={() => openDetail(t)}>Edit</button>
          <button type="button" class="sw-del" onclick={() => askDelete(t)}>Delete</button>
        {/snippet}
        <div
          id={`tx-${t.id}`}
          class="tx-row"
          class:highlight={t.id === highlightId}
          class:selected={selected.has(t.id)}
        >
          {#if selecting}
            <label class="tx-check">
              <input
                type="checkbox"
                aria-label="Select transaction"
                checked={selected.has(t.id)}
                onchange={(e) => toggleOne(t.id, e.currentTarget.checked)}
              />
            </label>
          {/if}
          <button
            type="button"
            class="tx-tap"
            aria-label={`${title}, ${money}`}
            onclick={() => (selecting ? toggleOne(t.id, !selected.has(t.id)) : openDetail(t))}
          >
            <span class="tx-l1">
              <span class="ell tx-name">{title}</span>
              <span class="amt-cell tabular" class:pos={t.amount_minor >= 0}>{money}</span>
            </span>
            <span class="tx-l2">
              <span class="cat-pill" style="--c:{cc}"><span class="ell">{cat?.name ?? "Uncategorised"}</span></span>
              <span class="tx-sub ell">
                {#if merchant}{merchant} • {/if}{accountName.get(t.account_id) ?? "—"}{grouped ? "" : ` · ${formatDate(t.posted_at)}`}
              </span>
              {#if t.linked_transaction_id}<span class="tx-flag" title="Transfer">⇄</span>{/if}
              {#if t.exclude_from_cashflow}<span class="tx-flag" title="Excluded from cashflow">excl.</span>{/if}
            </span>
          </button>
        </div>
      </SwipeRow>
    {/snippet}

    <!-- Infinite scroll's trigger: see `sentinelNear`. -->
    <div class="list-end" bind:this={sentinelEl}>
      {#if loadingMore}<span class="spinner" aria-label="Loading more transactions"></span>{/if}
    </div>
  {/if}
</section>

{#if selected.size > 0}
  <!-- Floating action bar: fixed to the viewport so it stays reachable no matter how far
       the (virtualised, possibly thousands-of-rows) list is scrolled. -->
  <div class="bulkbar" role="toolbar" aria-label="Bulk actions">
    <span class="count">{selected.size} selected</span>
    <button class="btn btn-sm" onclick={clearSelection} disabled={bulkBusy}>Clear</button>
    <span class="sep" aria-hidden="true"></span>

    <select class="select btn-sm" aria-label="Set category for selected" onchange={onBulkCategory} disabled={bulkBusy}>
      <option value="">Set category…</option>
      <option value="__clear__">— clear —</option>
      {#each categoryOptions(categories) as o}<option value={o.id}>{o.label}</option>{/each}
    </select>
    {#if people.list.length > 0}
      <select
        class="select btn-sm"
        aria-label="Attribute selected to"
        onchange={onBulkOwner}
        disabled={bulkBusy}
      >
        <option value="">Attribute to…</option>
        {#each ownershipOptions() as o (o.key)}<option value={o.key}>{o.label}</option>{/each}
        <!-- Distinct from "not set": there is no such state. This drops the per-transaction
             override so the rows go back to following their account. -->
        <option value="inherit">Follow the account</option>
      </select>
    {/if}
    <select class="select btn-sm" aria-label="Set merchant for selected" onchange={onBulkMerchant} disabled={bulkBusy}>
      <option value="">Set merchant…</option>
      <option value="__clear__">— clear —</option>
      {#each merchants as m}<option value={m.id}>{m.name}</option>{/each}
    </select>
    <select
      class="select btn-sm"
      aria-label="Set counterparty account for selected"
      onchange={onBulkCounterparty}
      disabled={bulkBusy}
    >
      <option value="">Money went to…</option>
      <option value="__clear__">— clear —</option>
      <!-- Every account, cash ones included: saying a payment went to your own savings is as
           legitimate an answer as saying it went to the mortgage, and the cashflow report treats
           the first as internal movement precisely because it was told so. -->
      {#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
    </select>
    <button class="btn btn-sm" onclick={() => bulkPatch({ exclude_from_cashflow: true })} disabled={bulkBusy}>Exclude From Cashflow</button>
    <button class="btn btn-sm" onclick={() => bulkPatch({ exclude_from_cashflow: false })} disabled={bulkBusy}>Include In Cashflow</button>

    <span class="sep" aria-hidden="true"></span>
    {#if confirmingDelete}
      <button class="btn btn-sm btn-danger" onclick={bulkDelete} disabled={bulkBusy}>
        Delete {selected.size}?
      </button>
      <button class="btn btn-sm" onclick={() => (confirmingDelete = false)} disabled={bulkBusy}>Cancel</button>
    {:else}
      <button class="btn btn-sm btn-danger" onclick={() => (confirmingDelete = true)} disabled={bulkBusy}>
        Delete
      </button>
    {/if}
    {#if bulkBusy}<span class="spinner" style="margin-left:4px"></span>{/if}
  </div>
{/if}

{#if compact}
  <Sheet bind:open={showAdd} title="New transaction" closeLabel="Cancel">
    <div class="sheet-form">
      {#if error}<div class="error-banner" style="margin-bottom:12px">{error}</div>{/if}
      {@render addFields()}
      <label class="switch sw-row" style="margin-top:12px">
        <input type="checkbox" bind:checked={form.exclude_from_cashflow} /><span class="track"></span>
        <span>Exclude From Cashflow</span>
      </label>
    </div>
    {#snippet footer()}
      <button type="button" class="btn btn-primary btn-block" onclick={addTx}>Save transaction</button>
    {/snippet}
  </Sheet>

  <Sheet bind:open={showMoreSheet} title="Transactions">
    <ul class="menu-list">
      <li>
        <button
          type="button"
          onclick={() => {
            showMoreSheet = false;
            selecting = true;
          }}
        >
          Select transactions
        </button>
      </li>
      <li>
        <a href="#/settings/import"><Icon name="download" size={18} />Import</a>
      </li>
      {#if accountId !== "" && unitsPanel === null}
        <li>
          <button
            type="button"
            onclick={() => {
              showMoreSheet = false;
              showValuation = !showValuation;
            }}
          >
            {showValuation ? "Close value editor" : "Set value"}
          </button>
        </li>
      {/if}
    </ul>
    <ul class="menu-list">
      <li><a href="#/settings/rules">Edit rules</a></li>
      <li><a href="#/settings/categories">Edit categories</a></li>
      <li><a href="#/settings/merchants">Edit merchants</a></li>
    </ul>
  </Sheet>

  <Sheet bind:open={showFilterSheet} title="Filter and sort">
    <div class="f-label">Sort by</div>
    <div class="seg" role="group" aria-label="Sort by">
      {#each SORT_OPTIONS as o (o.key)}
        <button
          type="button"
          class="seg-btn"
          class:active={sortKey === o.key}
          aria-label={`${o.label} — ${sortLabel(o.key)}. Tap to sort by ${o.label}.`}
          onclick={() => setSort(o.key)}
        >
          {o.label}
          {#if sortKey === o.key}<span class="caret" aria-hidden="true">{sortDir === "asc" ? "▲" : "▼"}</span>{/if}
        </button>
      {/each}
    </div>
    <div class="sheet-fields">
      {@render filterFields()}
    </div>
    <label class="switch sw-row" style="margin-top:14px">
      <input type="checkbox" bind:checked={filters.includeExcludedFromCashflow} />
      <span class="track"></span>
      <span>Include transactions excluded from cashflow</span>
    </label>
    {#snippet footer()}
      <button type="button" class="btn btn-block" disabled={filterCount === 0} onclick={resetFilters}>
        Reset filters and sort
      </button>
    {/snippet}
    <button
      type="button"
      class="btn btn-block"
      style="margin-top:14px"
      onclick={() => {
        showFilterSheet = false;
        showMoreSheet = true;
      }}
    >
      More actions…
    </button>
  </Sheet>

  <Sheet bind:open={detailOpen} title="Transaction" onclose={() => (detailId = null)}>
    {#if detailTx}
      {@const t = detailTx}
      {@const title = t.description || txName(t) || "—"}
      {@const merchant = merchantName.get(t.merchant_id ?? -1) ?? t.merchant ?? ""}
      {@const cat = t.category_id != null ? catById.get(t.category_id) : null}
      {@const owner = people.list.length > 0 ? ownerOf(t) : null}
      <div class="d-hero">
        <div class="d-amt tabular" class:pos={t.amount_minor >= 0}>
          {formatMoney(t.amount_minor, currencyOf.get(t.account_id) ?? t.currency_code)}
        </div>
        <div class="d-title">{title}</div>
        <div class="d-date">{formatDateLong(t.posted_at.slice(0, 10))}</div>
      </div>
      <div class="d-card">
        <div class="d-row">
          <span class="d-k">Category</span>
          <span class="d-v">{cat?.name ?? "Uncategorised"}<Icon name="chevron-right" size={16} /></span>
          <select
            class="pill-select"
            aria-label="Category"
            value={t.category_id ?? ""}
            onchange={(e) => setCategory(t, e.currentTarget.value === "" ? "" : Number(e.currentTarget.value))}
          >
            <option value="">— none —</option>
            {#each categoryOptions(categories) as o}<option value={o.id}>{o.label}</option>{/each}
          </select>
        </div>
        {#if owner}
          <div class="d-row">
            <span class="d-k">Attributed to</span>
            <span class="d-v">
              {ownershipLabel(owner.ownership)}{owner.inherited ? " (account)" : ""}<Icon name="chevron-right" size={16} />
            </span>
            <select
              class="pill-select"
              aria-label="Attributed to"
              value={t.ownership ? ownershipKey(t.ownership) : "inherit"}
              onchange={(e) => setOwner(t, e.currentTarget.value)}
            >
              <option value="inherit">Follow the account</option>
              {#each ownershipOptions() as o (o.key)}
                <option value={o.key}>{o.label}</option>
              {/each}
            </select>
          </div>
        {/if}
        <div class="d-row">
          <span class="d-k">Account</span>
          <span class="d-v">{accountName.get(t.account_id) ?? "—"}</span>
        </div>
        {#if merchant}
          <div class="d-row"><span class="d-k">Merchant</span><span class="d-v">{merchant}</span></div>
        {/if}
        {#if t.linked_transaction_id}
          <div class="d-row"><span class="d-k">Transfer</span><span class="d-v">Linked to another account ⇄</span></div>
        {/if}
        {#if t.external_data?.category || t.external_data?.type}
          <!-- What the bank feed said, which rules can match as "Source category" / "Source type". -->
          <div class="d-row stack">
            <span class="d-k">From {t.external_data.source}</span>
            <span class="d-v wrap-text">{[[t.external_data.group, t.external_data.category].filter(Boolean).join(" › "), t.external_data.type].filter(Boolean).join(" · ")}</span>
          </div>
        {/if}
        {#if t.notes}
          <div class="d-row stack"><span class="d-k">Notes</span><span class="d-v wrap-text">{t.notes}</span></div>
        {/if}
        <label class="switch d-row">
          <input
            type="checkbox"
            checked={t.exclude_from_cashflow}
            onchange={(e) => saveTx(t, { exclude_from_cashflow: e.currentTarget.checked })}
          />
          <span class="track"></span>
          <span class="d-k">Exclude from cashflow</span>
        </label>
      </div>
      <button type="button" class="d-delete" onclick={() => askDelete(t)}>Delete transaction</button>
    {/if}
  </Sheet>

  <Sheet bind:open={deletingOpen} title="Delete transaction?" closeLabel="Cancel" onclose={() => (deleteBusy = false)}>
    {#if deleting}
      <p class="d-warn">
        <strong>{deleting.description || txName(deleting) || "This transaction"}</strong>
        ({formatMoney(deleting.amount_minor, currencyOf.get(deleting.account_id) ?? deleting.currency_code)},
        {formatDate(deleting.posted_at)}) will be removed permanently.
      </p>
    {/if}
    {#snippet footer()}
      <button type="button" class="btn btn-danger btn-block" disabled={deleteBusy} onclick={confirmDeleteOne}>
        {deleteBusy ? "Deleting…" : "Delete"}
      </button>
    {/snippet}
  </Sheet>
{/if}
</div>

<style>
  /* ---- Stat card -------------------------------------------------------------- */
  /* Padding lives on each cell (matching the reference's per-cell p-4), not the card
     itself, so the divider between cells runs flush to the card's rounded edges. */
  .statcard {
    padding: 0;
  }
  .statbar {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
  }
  .statbar .stat {
    gap: 8px;
    padding: 16px;
  }
  .statbar .stat:not(:last-child) {
    border-right: 1px solid color-mix(in srgb, var(--text) 8%, transparent);
  }
  .statbar .label {
    font-size: 14px;
    font-weight: 400;
    text-transform: none;
    letter-spacing: normal;
    color: var(--text-muted);
  }
  .statbar .value {
    font-size: 20px;
    font-weight: 500;
    letter-spacing: normal;
  }
  /* Against the content column: with the panel docked, a 1024px window leaves 638px here and
     three money figures at 20px do not fit in 212px each. */
  @container main (max-width: 620px) {
    .statbar {
      grid-template-columns: 1fr;
    }
    .statbar .stat:not(:last-child) {
      border-right: none;
      border-bottom: 1px solid color-mix(in srgb, var(--text) 8%, transparent);
    }
    .statbar .stat {
      /* Label and figure side by side once each has a whole row to itself — three stacked
         two-line cells is 180px of a phone screen spent before the first transaction. */
      flex-direction: row;
      align-items: baseline;
      justify-content: space-between;
      gap: 12px;
      padding: 12px 14px;
    }
  }

  /* ---- Header "…" action menu --------------------------------------------------- */
  .menu-wrap {
    position: relative;
  }
  .action-menu {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 20;
    display: flex;
    flex-direction: column;
    min-width: 180px;
    padding: 6px;
    border-radius: var(--r);
    border: 1px solid var(--border-strong);
    background: var(--bg-elev);
    box-shadow: var(--shadow);
  }
  .action-item {
    padding: 8px 10px;
    border-radius: var(--r-sm);
    font-size: 13.5px;
    font-weight: 550;
    color: var(--text);
  }
  .action-item:hover {
    background: var(--hover);
  }

  /* ---- Filter popover ---------------------------------------------------------- */
  .filter-wrap {
    position: relative;
    flex: 0 0 auto;
  }
  .filter-panel {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 20;
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 220px;
    /* The button it hangs off sits at the right edge of a card that can be 300px wide, so a
       fixed 220px panel had nowhere to go but off the screen. */
    max-width: calc(100vw - 28px);
    padding: 14px;
    border-radius: var(--r);
    border: 1px solid var(--border-strong);
    background: var(--bg-elev);
    box-shadow: var(--shadow);
  }
  /* Wide enough for its four labelled selects once it has the room; on a phone it takes the
     card's width rather than a fraction of it. */
  @container main (max-width: 480px) {
    .filter-panel {
      width: min(280px, calc(100vw - 28px));
    }
  }

  /* ---- Infinite scroll ----------------------------------------------------------- */
  .list-end {
    display: flex;
    justify-content: center;
    min-height: 1px;
    padding: 12px 0;
  }

  /* ---- Search box + filter chips ---------------------------------------------- */
  .search-box {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: var(--r-sm);
    color: var(--text-muted);
    background: var(--surface);
    /* A flex item's min-width defaults to `auto`, i.e. it refuses to shrink below its
       content — so on a phone-width viewport this box held the row at its own min-content
       width and pushed the Filter button beside it off the right of the screen entirely.
       `.search-input` already carries this; the box around it has to as well or the input's
       willingness to shrink never reaches the row. */
    min-width: 0;
  }
  .search-box:focus-within {
    border-color: var(--text-muted);
  }
  .search-input {
    all: unset;
    flex: 1 1 auto;
    min-width: 0;
    font-size: 14px;
    color: var(--text);
  }
  .search-input::placeholder {
    color: var(--text-muted);
  }
  .chip-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    list-style: none;
    margin: 0 0 16px;
    padding: 0;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 6px 5px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    font-size: 14px;
    color: var(--text);
  }
  .chip :global(svg) {
    color: var(--text-muted);
  }
  .chip-x {
    all: unset;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    color: var(--text-muted);
    border-radius: 999px;
  }
  .chip-x:hover {
    color: var(--text);
  }

  /* ---- Column-label bar (a static inset header, matching the reference) -------- */
  .tx-head {
    display: grid;
    grid-template-columns: repeat(12, minmax(0, 1fr));
    align-items: center;
    padding: 12px 20px;
    margin-bottom: 16px;
    border-radius: var(--r);
    background: var(--surface-2);
    color: var(--text-muted);
    /* 560, not 480: the twelve tracks split as 8/2/2, so at 480 the Category and Amount cells
       are ~73px each while their labels ("Category label ↕", "Amount ↕") measure wider — the
       two header buttons then overlap, and a click aimed at Amount's centre lands on
       Category's caret. It is a real overlap, not a test artefact; it just needed a viewport
       narrow enough to show. Costs nothing elsewhere, because this table already scrolls
       inside its own overflow-x container rather than widening the page.
       Keep in lockstep with .tx-row below or the columns stop lining up. */
    min-width: 560px;
  }
  .th-tx {
    grid-column: span 8;
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .th-cat {
    grid-column: span 2;
  }
  .th-amt {
    grid-column: span 2;
    justify-self: end;
  }
  .col-label {
    font-size: 12px;
    font-weight: 500;
    text-transform: uppercase;
    white-space: nowrap;
  }
  /* Sortable column labels. Styled as the labels they replaced — the affordance is the caret
     and the hover, not a button chrome that would turn the header bar into a row of buttons. */
  .sort-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    /* The negative margin cancels the padding, so the label's leading edge (and, for the
       right-aligned Amount, its trailing edge) sits exactly where the plain <span> sat and
       still lines up with the rows beneath. The hover background is what bleeds outward. */
    padding: 2px 6px;
    margin: -2px -6px;
    border: 0;
    border-radius: var(--r-sm);
    background: none;
    font-family: inherit;
    letter-spacing: inherit;
    color: inherit;
    cursor: pointer;
  }
  .sort-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .sort-btn.active {
    color: var(--text);
  }
  /* The idle "↕" is a hint, not a state — kept faint so four of them don't read as four
     active sorts, and brought up on hover so the column announces that it's clickable. */
  .caret {
    font-size: 9px;
    opacity: 0.35;
  }
  .sort-btn:hover .caret,
  .sort-btn.active .caret {
    opacity: 1;
  }
  /* Date has no cell of its own — it rides along in the transaction column. Enough clear air
     from the "transaction" label (whose own -6px margin would otherwise close the flex gap to
     4px) that the two read as two controls rather than one phrase. */
  .th-date {
    margin-left: 12px;
  }

  .tx-list {
    display: flex;
    flex-direction: column;
  }
  .tx-list.grouped {
    gap: 24px;
  }
  /* Each day is its own two-tier card — a subtle inset wrapper (day-group) holding a
     brighter, shadowed card of rows (day-rows) — matching the reference exactly rather
     than a single flat list with plain divider text. */
  .day-group {
    background: var(--surface-2);
    border-radius: var(--r);
    padding: 4px;
  }
  .day-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 16px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-muted);
  }
  .day-head-left {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .day-date {
    text-transform: uppercase;
  }
  .day-total {
    font-weight: 500;
  }
  .day-rows {
    background: var(--surface);
    border-radius: var(--r-sm);
    box-shadow: var(--shadow);
  }

  .tx-row {
    display: grid;
    grid-template-columns: repeat(12, minmax(0, 1fr));
    align-items: center;
    padding: 16px;
    border-radius: var(--r-sm);
    border: 1px solid transparent;
    /* Matches .tx-head's min-width — the head is a separate grid, so the two only line up
       while these agree. */
    min-width: 560px;
  }
  .tx-row:hover {
    background: var(--hover);
  }
  .val-row {
    border-left: 2px solid var(--accent);
    background: color-mix(in srgb, var(--accent) 4%, transparent);
  }
  .val-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border-radius: var(--r-sm);
    background: var(--surface-2);
    color: var(--text-muted);
    font-size: 15px;
    flex: none;
  }
  .val-amount {
    color: var(--text-muted);
  }
  .only-mine {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    margin: 0 0 10px;
    cursor: pointer;
  }
  .owner-chip {
    position: relative;
    flex: none;
    cursor: pointer;
    font-size: 11px;
    font-weight: 600;
    padding: 1px 7px;
    border-radius: 999px;
    border: 1px solid var(--owner, var(--border));
    color: var(--owner, var(--text-muted));
    white-space: nowrap;
  }
  /* Inherited from the account: present, but not competing with the description. */
  .owner-chip.inherited {
    font-weight: 500;
    border-style: dashed;
    opacity: 0.72;
  }
  .tx-row.selected {
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }
  .tx-row.highlight {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    border-color: color-mix(in srgb, var(--accent) 40%, transparent);
    animation: tx-flash 1.8s ease-out;
  }

  .tx-name-cell {
    grid-column: span 8;
    display: flex;
    align-items: center;
    gap: 16px;
    min-width: 0;
  }
  .cat-cell {
    grid-column: span 2;
    min-width: 0;
    display: flex;
  }
  .amt-cell {
    grid-column: span 2;
    justify-self: end;
    text-align: right;
    white-space: nowrap;
    font-weight: 500;
    font-size: 14px;
  }

  .list-card {
    margin-top: 16px;
  }
  .toolbar {
    gap: 8px;
    margin-bottom: 16px;
  }
  /* Wide enough to need the filter popover's switch only where the shell's bar has dropped its
     own (App.svelte hides that one at this same 700px). */
  @container main (min-width: 701px) {
    .pop-switch {
      display: none;
    }
  }

  /* ---- Phone ---------------------------------------------------------------------------------
     Below ~576px of page the three columns cannot all fit, and the grid that used to be squeezed
     into them — then a card per transaction, with a pill and a badge row and a checkbox — spent
     most of the screen on chrome. This is a list in the sense iOS means it: grouped by day,
     one 56px row per transaction (name and amount, then a line saying where it went), a thin
     rule between them, nothing else. Everything a row used to carry inline — the category and
     owner pickers, the checkbox, the delete — moved to where it is out of the way until wanted:
     a tap opens the row's sheet, a swipe reveals Edit and Delete, Select is a mode.

     Markup is switched in script (`compact`), not here, so these rules style elements that
     exist only in this layout and nothing below can half-apply to the wide table. */
  .compact .list-card {
    margin-top: 10px;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: none;
    box-shadow: none;
  }
  /* Floats over the list, above the tab bar and clear of the home indicator; the page leaves
     room under its last row so nothing is stuck beneath it. */
  .dock {
    position: fixed;
    left: calc(12px + env(safe-area-inset-left));
    right: calc(12px + env(safe-area-inset-right));
    bottom: calc(var(--tabbar-h, 0px) + env(safe-area-inset-bottom) + 10px);
    z-index: 30;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  /* Searching: on the keyboard's top edge (see `searchingOnPhone`), with the tab bar gone.
     `top` + `translateY(-100%)` puts the dock's bottom edge on that line whatever its height. */
  .dock.searching {
    top: calc(var(--vv-bottom, 100dvh) - 8px);
    bottom: auto;
    transform: translateY(-100%);
  }
  .dock .search-box {
    flex: 1 1 0;
    min-width: 0;
    min-height: 48px;
    padding: 0 14px;
    border-radius: 24px;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.18);
  }
  .dock .tb-btn {
    width: 48px;
    height: 48px;
    border-radius: 50%;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.18);
  }
  .compact {
    padding-bottom: 76px;
  }
  .tb-btn {
    position: relative;
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    padding: 0;
    border: 1px solid var(--border-strong);
    border-radius: var(--r-sm);
    background: var(--surface);
    color: var(--text);
    cursor: pointer;
  }
  .tb-btn.on {
    border-color: var(--accent);
  }
  .tb-btn.primary {
    border-color: transparent;
    background: var(--accent);
    color: var(--accent-ink);
  }
  .tb-badge {
    position: absolute;
    top: -6px;
    right: -6px;
    display: grid;
    place-items: center;
    min-width: 17px;
    height: 17px;
    padding: 0 4px;
    border-radius: 9px;
    background: var(--accent);
    color: var(--accent-ink);
    font-size: 11px;
    font-weight: 650;
  }
  .select-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 40px;
    margin-bottom: 8px;
  }
  .link-btn {
    min-height: 44px;
    padding: 0 4px;
    margin: -2px 0;
    border: 0;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 16px;
    cursor: pointer;
  }
  .link-btn.strong {
    font-weight: 650;
  }
  /* One line that scrolls, not a block that wraps: a wrapped chip row is the same vertical
     cost as the filters it summarises. */
  .compact .chip-row {
    flex-wrap: nowrap;
    gap: 6px;
    margin: 0 -14px 8px;
    padding: 0 14px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .compact .chip-row::-webkit-scrollbar {
    display: none;
  }
  .compact .chip {
    flex: none;
    padding: 3px 4px 3px 10px;
    font-size: 13px;
    white-space: nowrap;
  }
  .compact .chip-x {
    padding: 5px;
  }

  .compact .tx-scroll {
    overflow-x: visible;
  }
  .compact .tx-list.grouped {
    gap: 12px;
  }
  .compact .day-group {
    padding: 0;
    background: none;
  }
  /* The day names itself while you are inside it. */
  .compact .day-head {
    position: sticky;
    top: var(--subbar-h, 0px);
    z-index: 4;
    padding: 6px 4px;
    background: var(--topbar-bg);
    backdrop-filter: blur(12px);
  }
  .compact .day-head-left {
    gap: 8px;
  }
  .compact .day-rows,
  .compact .tx-list:not(.grouped) {
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--r);
    background: var(--surface);
    box-shadow: none;
  }
  .compact .tx-row {
    position: relative;
    display: flex;
    align-items: stretch;
    min-width: 0;
    padding: 0;
    border: 0;
    border-radius: 0;
  }
  .compact .tx-row:hover {
    background: none;
  }
  .compact .tx-row.selected {
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }
  .compact .tx-row::after {
    content: "";
    position: absolute;
    left: 14px;
    right: 0;
    bottom: 0;
    height: 1px;
    background: var(--border);
  }
  /* Whole-selector :global — `.swipe` belongs to SwipeRow, and :global may not sit mid-selector. */
  :global(.tx-page.compact .day-rows > .swipe:last-child .tx-row::after),
  :global(.tx-page.compact .tx-list:not(.grouped) > .swipe:last-child .tx-row::after),
  .compact .day-rows > .tx-row:last-child::after {
    display: none;
  }
  .compact .tx-row > .tx-check {
    align-self: stretch;
    padding: 0 0 0 14px;
    margin: 0;
  }
  .tx-tap {
    all: unset;
    box-sizing: border-box;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 56px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 3px;
    padding: 9px 14px;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }
  .tx-tap:active {
    background: var(--hover);
  }
  .tx-tap:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .tx-l1 {
    display: flex;
    align-items: baseline;
    gap: 12px;
    min-width: 0;
  }
  .tx-l1 .tx-name {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 15px;
  }
  .tx-l1 .amt-cell {
    flex: none;
    font-size: 15px;
    font-weight: 600;
  }
  .tx-l2 {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  /* The category is a dot and a word. The colour survives as the dot; the word stays legible
     in the text colour, because a pale category colour as text on white is not. */
  .compact .cat-pill {
    flex: 0 1 auto;
    max-width: 55%;
    gap: 5px;
    padding: 0;
    border: 0;
    background: none;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--text-muted);
    cursor: inherit;
  }
  .compact .cat-pill::before {
    content: "";
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--c);
  }
  .compact .tx-sub {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 12.5px;
  }
  .compact .tx-sub::before {
    content: "·";
    margin-right: 6px;
  }
  .tx-flag {
    flex: none;
    font-size: 11px;
    color: var(--text-faint);
  }
  .sw-edit {
    background: color-mix(in srgb, var(--text) 42%, var(--bg));
  }
  .sw-del {
    background: var(--negative);
  }
  .compact .tx-row.val-row {
    gap: 10px;
    padding: 10px 14px;
    align-items: center;
  }
  .compact .val-row .tx-name-cell {
    flex: 1 1 auto;
    gap: 10px;
  }
  .compact .val-row .tx-check,
  .compact .val-row .cat-cell {
    display: none;
  }
  .compact .val-row .amt-cell {
    flex: none;
  }
  .compact .pagination {
    margin-top: 10px;
    padding-top: 10px;
    justify-content: center;
  }
  /* One line that scrolls, like the chips: five bulk pickers wrapped to four lines was a
     quarter of the screen. */
  .compact .bulkbar {
    flex-wrap: nowrap;
    overflow-x: auto;
    padding: 8px 12px;
    scrollbar-width: none;
  }
  .compact .bulkbar::-webkit-scrollbar {
    display: none;
  }
  .compact .bulkbar .count,
  .compact .bulkbar :global(.btn) {
    flex: none;
    white-space: nowrap;
  }
  .compact .bulkbar :global(.select) {
    flex: 0 0 150px;
  }

  /* ---- Sheets ------------------------------------------------------------------------------ */
  .btn-block {
    width: 100%;
    justify-content: center;
  }
  .sw-row {
    display: flex;
    flex-direction: row-reverse;
    justify-content: space-between;
    font-size: 15px;
    color: var(--text);
  }
  .sheet-form .grid {
    grid-template-columns: 1fr !important;
    gap: 12px;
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
  .menu-list :is(a, button) {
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
  .menu-list :is(a, button):active {
    background: var(--hover);
  }
  .menu-list :is(a, button):focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .f-label {
    margin: 6px 0 8px;
    font-size: 12px;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-faint);
  }
  .seg {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 2px;
    padding: 3px;
    border-radius: 10px;
    background: var(--surface-2);
  }
  .seg-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 3px;
    min-height: 38px;
    padding: 0 2px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    font-size: 13.5px;
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
  }
  .seg-btn.active {
    background: var(--surface);
    color: var(--text);
    box-shadow: var(--shadow);
  }
  .seg-btn .caret {
    opacity: 1;
  }
  .sheet-fields {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-top: 18px;
  }
  .d-hero {
    padding: 4px 0 16px;
    text-align: center;
  }
  .d-amt {
    font-size: 32px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }
  .d-title {
    margin-top: 4px;
    font-size: 16px;
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .d-date {
    margin-top: 2px;
    font-size: 13px;
    color: var(--text-muted);
  }
  .d-card {
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--r);
    background: var(--surface);
  }
  .d-row {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 48px;
    padding: 8px 16px;
  }
  .d-row + .d-row {
    border-top: 1px solid var(--border);
  }
  .d-row.stack {
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  .d-k {
    flex: none;
    font-size: 15px;
    color: var(--text);
  }
  .d-v {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    font-size: 15px;
    color: var(--text-muted);
    text-align: right;
  }
  .d-v.wrap-text {
    text-align: left;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .d-row.switch {
    flex-direction: row-reverse;
    font-size: 15px;
  }
  .d-delete {
    width: 100%;
    min-height: 50px;
    margin-top: 16px;
    border: 1px solid var(--border);
    border-radius: var(--r);
    background: var(--surface);
    color: var(--negative);
    font: inherit;
    font-size: 16px;
    font-weight: 600;
    cursor: pointer;
  }
  .d-warn {
    margin: 4px 0 8px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }

  .tx-check {
    flex: 0 0 auto;
    display: inline-flex;
    align-items: center;
  }
  /* Light, rounded checkbox matching the reference's `checkbox--light` — a subtle grey box
     at rest, filled on select. */
  .tx-check input {
    appearance: none;
    -webkit-appearance: none;
    width: 18px;
    height: 18px;
    margin: 0;
    border-radius: 6px;
    border: 1.5px solid color-mix(in srgb, var(--text) 13%, transparent);
    background: var(--surface);
    cursor: pointer;
    flex: 0 0 auto;
    transition: background 0.12s, border-color 0.12s;
  }
  .tx-check input:hover {
    border-color: color-mix(in srgb, var(--text) 32%, transparent);
  }
  .tx-check input:checked {
    background-color: var(--accent);
    border-color: var(--accent);
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%23fff' stroke-width='3.5' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M20 6 9 17l-5-5'/%3E%3C/svg%3E");
    background-size: 12px;
    background-position: center;
    background-repeat: no-repeat;
  }
  .tx-check input:indeterminate {
    background-color: var(--accent);
    border-color: var(--accent);
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%23fff' stroke-width='3.5' stroke-linecap='round'%3E%3Cpath d='M5 12h14'/%3E%3C/svg%3E");
    background-size: 12px;
    background-position: center;
    background-repeat: no-repeat;
  }
  .avatar {
    flex: 0 0 auto;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    font-weight: 600;
    background: var(--surface-2);
    color: var(--text-muted);
  }
  .tx-main {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .tx-name-row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .tx-name {
    font-weight: 500;
    font-size: 14px;
    line-height: 1.3;
    color: var(--text);
  }
  .tx-sub {
    font-size: 12px;
    font-weight: 400;
    line-height: 1.3;
    color: var(--text-muted);
  }
  .ell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Category pill: a colour-coded chip (matching Categories/Dashboard) with the real
     <select> laid transparently on top, so the native picker still drives setCategory. */
  .cat-pill {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 4px 6px;
    border-radius: 999px;
    border: 1px solid color-mix(in oklab, var(--c) 10%, transparent);
    font-size: 14px;
    font-weight: 500;
    color: var(--c);
    background: color-mix(in oklab, var(--c) 10%, transparent);
    cursor: pointer;
  }
  .cat-pill .pill-icon {
    flex: 0 0 auto;
    display: inline-flex;
    line-height: 1;
  }
  .pill-select {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 0;
    border: none;
    opacity: 0;
    cursor: pointer;
    appearance: none;
    /* Invisible, but it is what takes focus on a tap — and iOS zooms the page into any focused
       field set under 16px. Free to set, since nothing of it is drawn. */
    font-size: 16px;
  }

  /* Floating bulk-action bar, centred near the bottom of the viewport. */
  .bulkbar {
    position: fixed;
    left: 50%;
    bottom: max(18px, env(safe-area-inset-bottom));
    transform: translateX(-50%);
    z-index: 30;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    /* Centred on the screen, so trimming both insets keeps it clear of a Dynamic Island on
       either side. */
    max-width: calc(100vw - 24px - env(safe-area-inset-left) - env(safe-area-inset-right));
    padding: 10px 14px;
    border: 1px solid var(--border-strong);
    border-radius: 12px;
    background: var(--bg-elev);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.28);
  }
  /* On a phone the tab bar owns the bottom of the screen, so the bar sits above it rather than
     under it, and spans the width instead of centring a pill that would wrap to four lines.
     A viewport query, not a container one: it is dodging the fixed tab bar, which is a fact
     about the screen. */
  @media (max-width: 720px) {
    .bulkbar {
      left: 8px;
      right: 8px;
      /* In viewport units, like every other fixed element on a phone — `right: 8px` measures
         from the layout viewport's edge, which is off the side of the screen. */
      width: calc(100dvw - 16px);
      /* Anchored the same way the tab bar is, and for the same reason — `bottom` resolves
         against the layout viewport, which is taller than the visible one while a phone
         browser's toolbars are up. `top` + `translateY(-100%)` rather than a computed `top`
         because this bar's height depends on how many of its controls have wrapped: growing
         downward from the line and then lifting it by its own height puts its *bottom* edge on
         that line whatever it turns out to be. */
      top: calc(100dvh - var(--tabbar-h) - 8px - env(safe-area-inset-bottom));
      bottom: auto;
      transform: translateY(-100%);
      max-width: none;
      gap: 6px;
    }
    .bulkbar :global(.select) {
      flex: 1 1 128px;
      min-width: 0;
    }
    /* The vertical rule between "clear" and the editing controls reads as clutter once the bar
       is a block of wrapped rows rather than one line. */
    .bulkbar .sep {
      display: none;
    }
    .bulkbar .count {
      flex: 1 0 100%;
    }
  }
  .bulkbar .count {
    font-weight: 600;
    white-space: nowrap;
  }
  .bulkbar .sep {
    width: 1px;
    align-self: stretch;
    background: var(--border);
    margin: 2px 2px;
  }

  @keyframes tx-flash {
    from {
      background: color-mix(in srgb, var(--accent) 34%, transparent);
    }
  }
  /* The controls that stayed pointer-sized: a 20px sort label, a 21px search field and a 30px
     page number are each fine under a mouse and each a miss under a thumb. Only the box grows;
     nothing is redrawn. */
  @media (pointer: coarse) {
    .search-box {
      min-height: 44px;
    }
    .search-input {
      /* 16px, or iOS Safari zooms the viewport to the field on focus and never zooms back. */
      font-size: 16px;
      align-self: stretch;
    }
    .sort-btn {
      /* 14px either side of a 16px line box is 44px, and the matching negative margin keeps
         the labels lined up with the rows below exactly where they were. */
      padding: 14px 6px;
      margin: -14px -6px;
    }
    .pager-nav,
    .pager-num {
      min-width: 44px;
      min-height: 44px;
      justify-content: center;
    }
    .pager-num {
      display: inline-flex;
      align-items: center;
    }
    .only-mine {
      min-height: 44px;
    }
    /* The row's checkbox is drawn at 18px and is the target for selecting a transaction — the
       first step of every bulk edit. Padding plus an equal negative margin grows the label to
       44x44 around the same 18px box, so the row's layout is untouched. */
    .tx-check {
      padding: 13px;
      margin: -13px;
    }
    .search-input {
      /* `align-self: stretch` does not survive the `all: unset` this input carries, so state
         the height the box now has. */
      min-height: 40px;
    }
  }
</style>
