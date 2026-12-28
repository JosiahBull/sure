<!--
  One cell of an iOS-style list: a title with an optional value on its right, a muted line under
  it, and a chevron. The whole cell is the tap target; anything you can do to the thing it names
  lives one tap further in (a sheet), or behind a swipe when `actions` is given — the same
  gesture, and the same two buttons, as a transaction row.

  Sits inside a `.list-group`, which draws the hairlines between cells.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import SwipeRow from "./SwipeRow.svelte";

  type Props = {
    title: string;
    /** Right of the title: a balance, a count. */
    value?: string;
    /** Colours the value as money going out. */
    negative?: boolean;
    /** Colours the value as a state rather than an amount: a connection's health, say. */
    tone?: "ok" | "warn" | "bad" | "idle" | null;
    /** The muted line under the title. */
    subtitle?: string;
    /** A colour dot leading the subtitle — an owner, a category. */
    dot?: string | null;
    /** Faint text ending the subtitle's line. */
    flag?: string | null;
    /** Drawn before the title block, e.g. an avatar. */
    leading?: Snippet;
    /** Tree depth, for a nested list. */
    indent?: number;
    /** Dims the whole cell: a thing that is off, not gone. */
    muted?: boolean;
    /** The cell's accessible name; defaults to the title and value. */
    label?: string;
    onclick: () => void;
    /** Buttons revealed by swiping left. The last is the one a long swipe fires. */
    actions?: Snippet;
    swipeOpen?: boolean;
    onswipeopen?: () => void;
    onswipeclose?: () => void;
    onswipefull?: () => void;
  };
  let {
    title,
    value,
    negative = false,
    tone = null,
    subtitle,
    dot = null,
    flag = null,
    leading,
    indent = 0,
    muted = false,
    label,
    onclick,
    actions,
    swipeOpen = false,
    onswipeopen,
    onswipeclose,
    onswipefull,
  }: Props = $props();
</script>

{#snippet cell()}
  <div class={["lr", { muted }]} style:--indent={indent}>
    <button
      type="button"
      class="lr-tap"
      aria-label={label ?? (value ? `${title}, ${value}` : title)}
      aria-haspopup="dialog"
      {onclick}
    >
      {#if leading}<span class="lr-leading">{@render leading()}</span>{/if}
      <span class="lr-text">
        <span class="lr-l1">
          <span class="lr-title">{title}</span>
          {#if value}<span class={[["lr-value tabular ", tone ?? ""].join(""), { neg: negative }]}>{value}</span>{/if}
        </span>
        {#if subtitle || flag}
          <span class="lr-l2">
            {#if dot}<span class="lr-dot" style="--c:{dot}" aria-hidden="true"></span>{/if}
            <span class="lr-sub">{subtitle ?? ""}</span>
            {#if flag}<span class="lr-flag tabular">{flag}</span>{/if}
          </span>
        {/if}
      </span>
    </button>
    <span class="lr-chev" aria-hidden="true"><Icon name="chevron-right" size={18} /></span>
  </div>
{/snippet}

{#if actions}
  <SwipeRow open={swipeOpen} onopen={onswipeopen} onclose={onswipeclose} onfull={onswipefull} {actions}>
    {@render cell()}
  </SwipeRow>
{:else}
  {@render cell()}
{/if}

<style>
  .lr {
    position: relative;
    display: flex;
    align-items: center;
    background: var(--surface);
  }
  /* The hairline is inset to where the text starts, as iOS draws it; `.list-group` removes the
     last one. */
  .lr::after {
    content: "";
    position: absolute;
    left: calc(var(--list-pad) + var(--indent) * 18px);
    right: 0;
    bottom: 0;
    height: 1px;
    background: var(--border);
  }
  .lr-tap {
    all: unset;
    box-sizing: border-box;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 54px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 9px 4px 9px calc(var(--list-pad) + var(--indent) * 18px);
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }
  .lr:has(.lr-tap:active) {
    background: var(--hover);
  }
  /* Only where there is a pointer to hover with: on a phone `:hover` sticks to the last row
     tapped, long after the sheet it opened has closed. */
  @media (hover: hover) {
    .lr:hover {
      background: var(--hover);
    }
  }
  .lr-tap:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .lr-leading {
    flex: none;
    display: flex;
  }
  .lr-text {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .lr-l1,
  .lr-l2 {
    display: flex;
    align-items: baseline;
    gap: 12px;
    min-width: 0;
  }
  .lr-title {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 15px;
    font-weight: 550;
  }
  .lr-value {
    flex: none;
    font-size: 15px;
    font-weight: 600;
  }
  .lr-value.ok {
    color: var(--positive);
  }
  .lr-value.warn {
    color: var(--warn);
  }
  .lr-value.bad {
    color: var(--negative);
  }
  .lr-value.idle {
    font-weight: 500;
    color: var(--text-muted);
  }
  .lr-l2 {
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .lr-sub {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lr-dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--c);
  }
  .lr-flag {
    flex: none;
    font-size: 12px;
    color: var(--text-faint);
  }
  .muted .lr-title,
  .muted .lr-value {
    color: var(--text-muted);
  }
  .lr-chev {
    flex: none;
    display: flex;
    padding: 0 calc(var(--list-pad) - 6px) 0 4px;
    color: var(--text-faint);
  }
</style>
