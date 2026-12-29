<script lang="ts">
  // The watch party's chat: what's been said, the newest at the bottom, and
  // what you're saying under it.
  import { onMount } from "svelte";
  import { typed } from "./api";

  let { c }: { c: any } = $props();

  // What you're typing is kept by the core too (a pause after it's typed),
  // so it's there when you come back.
  let text = $state("");
  let pending: ReturnType<typeof setTimeout> | undefined;
  onMount(() => {
    text = c.draft;
    return () => {
      if (pending) keep();
    };
  });
  function keep() {
    clearTimeout(pending);
    pending = undefined;
    typed(c.typed, text);
  }
  function changed() {
    clearTimeout(pending);
    pending = setTimeout(keep, 400);
  }
  function send(e: Event) {
    e.preventDefault();
    if (!text.trim()) return;
    clearTimeout(pending);
    pending = undefined;
    typed(c.say, text);
    text = "";
    end = true;
  }

  // It stays at the newest line, unless you've scrolled up to read (what
  // you say yourself takes you back down); the keyboard coming up counts.
  let list: HTMLElement | undefined = $state();
  let end = true;
  const down = () => list && (list.scrollTop = list.scrollHeight);
  let newest = $derived(c.rows.length + (c.rows.at(-1)?.text ?? ""));
  $effect(() => {
    void newest;
    if (end) down();
  });
  $effect(() => {
    if (!list) return;
    const seen = new ResizeObserver(() => end && down());
    seen.observe(list);
    return () => seen.disconnect();
  });
  function scrolled() {
    if (list) end = list.scrollHeight - list.scrollTop - list.clientHeight < 40;
  }
</script>

<div class="said" bind:this={list} onscroll={scrolled} role="log" aria-label="Chat">
  {#each c.rows as r}
    {#if r.news}
      <p class="news"><span>{r.text}</span><time>{r.time}</time></p>
    {:else}
      {#if r.name}
        <p class="who" class:you={r.you}><b>{r.name}</b><time>{r.time}</time></p>
      {/if}
      <p class="line">{r.text}</p>
    {/if}
  {/each}
</div>
<form onsubmit={send}>
  <input
    bind:value={text}
    oninput={changed}
    placeholder="Say something…"
    aria-label="Say something"
    maxlength={c.longest}
    enterkeyhint="send"
    autocomplete="off"
  />
  <!-- (The keyboard stays up: the field keeps the focus.) -->
  <button type="submit" disabled={!text.trim()} onpointerdown={(e) => e.preventDefault()}>Send</button>
</form>

<style>
  .said {
    flex: 1; min-height: 0; overflow-y: auto; overscroll-behavior: contain;
    display: flex; flex-direction: column; gap: 3px;
  }
  /* (A few lines sit at the bottom, by where you type.) */
  .said > :global(:first-child) { margin-top: auto; }
  p { margin: 0; }
  time { flex: none; font-size: 11px; color: var(--faint); font-weight: 400; }
  .news, .who { display: flex; justify-content: space-between; align-items: baseline; gap: 10px; }
  .news { font-size: 12px; color: var(--muted); padding-top: 5px; }
  .who { font-size: 13px; padding-top: 8px; }
  .who.you b { color: var(--accent); }
  .line { font-size: 15px; white-space: pre-wrap; }
  form { flex: none; display: flex; gap: 8px; }
  input {
    flex: 1; min-width: 0; padding: 12px 14px; border-radius: var(--r10, 10px);
    border: 1px solid var(--line); background: var(--bg); color: var(--text); font-size: 15px;
  }
  input:focus { outline: none; border-color: var(--accent); }
  form button {
    flex: none; font: inherit; font-size: 14px; font-weight: 600; padding: 0 18px;
    border: none; border-radius: var(--r10, 10px); background: var(--accent-gradient); color: var(--on-accent);
  }
  form button:disabled { opacity: 0.45; }
</style>
