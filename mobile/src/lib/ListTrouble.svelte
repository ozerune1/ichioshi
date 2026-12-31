<script lang="ts">
  // Changes that haven't got to your lists: what's wrong, trying again, and
  // where they're all listed (More › Lists).
  import Button from "./Button.svelte";
  import { goTab } from "./api";
  import { app } from "./store.svelte";
  let { trouble }: { trouble: { text: string; again: any } | null } = $props();
  function details() {
    app.section = { key: "lists", name: "Lists" };
    goTab("more");
  }
</script>

{#if trouble}
  <div class="trouble" role="status">
    <p>⚠ {trouble.text}</p>
    <div class="row">
      <Button b={trouble.again} small />
      <button class="link" onclick={details}>Details</button>
    </div>
  </div>
{/if}

<style>
  .trouble { border: 1px solid var(--gold); border-radius: var(--r12, 12px); background: var(--surface); padding: 10px 14px; margin-bottom: 10px; display: flex; flex-direction: column; gap: 8px; }
  p { margin: 0; font-size: 13px; color: var(--gold); }
  .row { display: flex; align-items: center; gap: 12px; }
  .link { background: none; border: none; color: var(--accent); font: inherit; font-size: 13px; padding: 2px 4px; }
</style>
