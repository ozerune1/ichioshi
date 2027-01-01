<script lang="ts">
  // A text field from the view: what's typed goes to the core as it's
  // typed; while typing, the view's own text (a moment behind) is ignored.
  import { typed, type Field } from "./api";

  // `lines`: a box of several lines, to write in.
  let {
    f,
    label = "",
    hint = "",
    secret = false,
    lines = false,
  }: { f: Field; label?: string; hint?: string; secret?: boolean; lines?: boolean } = $props();

  let value = $state("");
  let editing = $state(false);
  let shown = $state(false);
  $effect(() => {
    if (!editing) value = f.value;
  });

  // What's typed goes to the core once typing pauses (and at once when
  // the field's left or submitted), not at every key.
  let pending: ReturnType<typeof setTimeout> | undefined;
  function send() {
    clearTimeout(pending);
    pending = undefined;
    if (value !== f.value) typed(f.id, value);
  }
  function onInput(e: Event) {
    value = (e.target as HTMLInputElement | HTMLTextAreaElement).value;
    clearTimeout(pending);
    pending = setTimeout(send, 250);
  }
  function left() {
    send();
    editing = false;
  }
</script>

<label class="field">
  {#if label}<span class="name">{label}</span>{/if}
  <span class="row">
    {#if lines}
      <textarea
        rows="4"
        {value}
        placeholder={hint}
        oninput={onInput}
        onfocus={() => (editing = true)}
        onblur={left}
        autocapitalize="sentences"
      ></textarea>
    {:else}
      <input
        type={secret && !shown ? "password" : "text"}
        {value}
        placeholder={hint}
        oninput={onInput}
        onfocus={() => (editing = true)}
        onblur={left}
        onkeydown={(e) => e.key === "Enter" && send()}
        autocapitalize="off"
        autocomplete="off"
        spellcheck="false"
      />
    {/if}
    {#if secret}
      <button type="button" class="eye" onclick={() => (shown = !shown)}>{shown ? "Hide" : "Show"}</button>
    {/if}
  </span>
</label>

<style>
  .field { display: flex; flex-direction: column; gap: 6px; }
  .name { font-size: 13px; color: var(--muted); }
  .row { display: flex; gap: 8px; }
  input, textarea {
    flex: 1; min-width: 0; padding: 12px 14px; border-radius: var(--r10, 10px);
    border: 1px solid var(--line); background: var(--bg); color: var(--text); font-size: 15px;
  }
  textarea { resize: vertical; line-height: 1.4; }
  input:focus, textarea:focus { outline: none; border-color: var(--accent); }
  .eye {
    flex: none; font: inherit; font-size: 13px; padding: 0 12px; border-radius: var(--r10, 10px);
    border: 1px solid var(--line); background: var(--surface2); color: var(--muted);
  }
</style>
