<script lang="ts">
  import { theme, setTheme, resolvedTheme, type ThemePref } from "../lib/theme.svelte";
  import Icon from "../lib/Icon.svelte";

  const THEMES: { key: ThemePref; label: string }[] = [
    { key: "auto", label: "Automatic" },
    { key: "light", label: "Light" },
    { key: "dark", label: "Dark" },
  ];
</script>

<h1 style="font-size:20px;margin-bottom:14px">Appearance</h1>

<div class="settings-groups">
  <h2 class="menu-caption">Theme</h2>
  <ul class="menu-list" role="radiogroup" aria-label="Theme">
    {#each THEMES as t}
      <li>
        <button
          type="button"
          role="radio"
          aria-checked={theme.pref === t.key}
          onclick={() => setTheme(t.key)}
        >
          <span class="grow">{t.label}</span>
          {#if theme.pref === t.key}<span class="check"><Icon name="check" size={18} /></span>{/if}
        </button>
      </li>
    {/each}
  </ul>
  <p class="menu-note">
    Automatic follows your device{theme.pref === "auto" ? ` — currently ${resolvedTheme()}` : ""}.
  </p>
</div>

<style>
  .settings-groups {
    max-width: 640px;
  }
  .check {
    display: flex;
    color: var(--accent);
  }
  .check :global(svg) {
    color: var(--accent);
  }
</style>
