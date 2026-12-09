<!--
  "Delete X?" — the one confirmation every list in Settings asks before removing something.
  Open while `name` is set; Cancel, the scrim and Escape all close it without deleting.
-->
<script lang="ts">
  import Sheet from "./Sheet.svelte";

  type Props = {
    /** What is being deleted, e.g. "merchant". */
    noun: string;
    /** The item's name; the sheet is open while this is set. */
    name: string | null;
    /** What else goes with it, as a clause: "and its transactions". */
    consequence?: string;
    /** "Delete", or "Remove" for something that is let go of rather than destroyed. */
    verb?: string;
    /** A condition worth saying before the button is pressed. */
    note?: string;
    error?: string | null;
    busy?: boolean;
    onconfirm: () => void;
    onclose: () => void;
  };
  let { noun, name, consequence, verb = "Delete", note, error = null, busy = false, onconfirm, onclose }: Props = $props();
  const removed = $derived(verb === "Delete" ? "removed permanently" : "removed");
</script>

<Sheet open={name !== null} title="{verb} {noun}?" closeLabel="Cancel" {onclose}>
  {#if name !== null}
    <p class="sheet-warn">
      <strong>{name}</strong>{consequence ? ` ${consequence}` : ""} will be {removed}.
    </p>
    {#if note}<p class="small muted" style="margin:0 0 8px">{note}</p>{/if}
    {#if error}<div class="error-banner">{error}</div>{/if}
  {/if}
  {#snippet footer()}
    <button type="button" class="btn btn-danger btn-block" disabled={busy} onclick={onconfirm}>
      {busy ? `${verb === "Delete" ? "Deleting" : "Removing"}…` : verb}
    </button>
  {/snippet}
</Sheet>
