<script lang="ts">
  // Your notes on a title, kept on your lists: to read, and to write.
  import Button from "./Button.svelte";
  import Field from "./Field.svelte";
  let { notes }: { notes: any[] } = $props();
</script>

{#each notes as n}
  <div class="note">
    {#if n.editing}
      <Field f={n.editing.field} label={n.title} hint={n.editing.hint} lines />
      <p class="faint small">{n.editing.place}</p>
      {#if n.editing.changed}<p class="small changed">{n.editing.changed}</p>{/if}
      <div class="buttons">
        <Button b={n.editing.save} kind="primary" small />
        <Button b={n.editing.cancel} kind="secondary" small />
      </div>
    {:else}
      {#if n.text}
        <span class="faint small">{n.title}</span>
        <p class="text">{n.text}</p>
      {/if}
      <div class="open"><Button b={n.edit} kind="link" small /></div>
    {/if}
  </div>
{/each}

<style>
  .note { display: flex; flex-direction: column; gap: 6px; }
  p { margin: 0; }
  .text { font-size: 14px; line-height: 1.4; }
  .text, .changed { white-space: pre-wrap; overflow-wrap: anywhere; }
  .changed { color: var(--gold); }
  .buttons { display: flex; gap: 8px; }
  .open { margin: 0 -12px; }
</style>
