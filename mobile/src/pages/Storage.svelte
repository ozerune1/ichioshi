<script lang="ts">
  // Storage: what's kept on the phone to watch, read or play offline, a
  // card each (biggest first, or untouched longest), to play or read, open or delete.
  import Button from "../lib/Button.svelte";
  import Poster from "../lib/Poster.svelte";
  import { press } from "../lib/api";

  let { page }: { page: any } = $props();
</script>

<div class="page">
  <p class="summary">{page.summary}</p>
  <p class="muted small">{page.about}</p>

  <div class="chips">
    {#each page.sorts as s}
      <button class="chip" class:on={s.on} onclick={() => press(s.id)}>{s.label}</button>
    {/each}
  </div>
  {#if page.kinds.length}
    <div class="chips">
      {#each page.kinds as k}
        <button class="chip" class:on={k.on} onclick={() => press(k.id)}>{k.label}</button>
      {/each}
    </div>
  {/if}

  {#if page.empty}<p class="muted empty">{page.empty}</p>{/if}
  {#if page.hidden}<p class="muted small">{page.hidden}</p>{/if}
  {#if page.measuring && !page.rows.length && !page.empty}<p class="muted empty">Calculating…</p>{/if}

  {#each page.rows as r (r.key)}
    <div class="card">
      <span class="thumb"><Poster src={r.cover} radius={6} /></span>
      <span class="info">
        <span class="label">{r.label}</span>
        <b>{r.title}</b>
        <span class="small"><span class="size">{r.size}</span> · {r.what}</span>
        {#if r.when}<span class="muted small">{r.when}</span>{/if}
        {#if r.why}<span class="small warn">{r.why}</span>{/if}
        <span class="buttons">
          {#if r.start}<Button b={r.start} small />{/if}
          {#if r.open}<Button b={r.open} small />{/if}
          <Button b={r.delete} kind="danger" small />
        </span>
      </span>
    </div>
  {/each}
</div>

<style>
  .page { padding: 14px 16px 28px; display: flex; flex-direction: column; gap: 10px; }
  p { margin: 0; }
  .summary { font-weight: 600; }
  .empty { text-align: center; padding: 40px 0; }
  .warn { color: var(--gold); }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chip {
    font: inherit; font-size: 13px; padding: 6px 12px; border-radius: var(--pill, 999px);
    border: 1px solid var(--line); background: var(--surface); color: var(--muted);
  }
  .chip.on { background: var(--accent-gradient); border-color: transparent; color: var(--on-accent); }
  .card { background: var(--surface); border: 1px solid var(--line); border-radius: var(--r12, 12px); padding: 12px; display: flex; gap: 12px; align-items: flex-start; }
  .thumb { width: 48px; flex: none; }
  .info { display: flex; flex-direction: column; gap: 3px; min-width: 0; flex: 1; }
  .info b { font-size: 15px; word-break: break-word; }
  .label { font-size: 10px; font-weight: 600; letter-spacing: 0.03em; text-transform: uppercase; color: var(--muted); }
  .size { font-weight: 600; }
  .buttons { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 4px; }
</style>
