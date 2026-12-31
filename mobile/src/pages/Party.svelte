<script lang="ts">
  // The watch party: host one or join one; then its waiting room: what's
  // watched now and next, who's there; and, on its other tab, the chat.
  import Button from "../lib/Button.svelte";
  import Chat from "../lib/Chat.svelte";
  import Form from "../lib/Form.svelte";
  import Poster from "../lib/Poster.svelte";
  import { press } from "../lib/api";
  import { say } from "../lib/store.svelte";

  let { page }: { page: any } = $props();
</script>

{#snippet queued(r: any)}
  <div class="item">
    <span class="thumb"><Poster src={r.cover} radius={6} /></span>
    <div class="info">
      <b>{r.title}</b>
      {#if r.which}<span class="muted small">{r.which}</span>{/if}
      <span class="faint tiny">{r.by}</span>
      {#if r.who}<span class="tiny" class:good={r.ready} class:muted={!r.ready}>{r.who}</span>{/if}
      {#if r.state?.why}
        <button class="state {r.state.tone}" onclick={() => say(r.state.why)}>{r.state.text}</button>
      {:else if r.state}
        <span class="state {r.state.tone}">{r.state.text}</span>
      {/if}
    </div>
    {#if r.order.length}
      <div class="order">
        {#each r.order as b, i}
          <button disabled={!b.id} aria-label={i ? "Later" : "Sooner"} onclick={() => press(b.id)}>{b.label}</button>
        {/each}
      </div>
    {/if}
    {#if r.buttons.length}
      <div class="buttons">
        {#each r.buttons as b}<Button {b} small />{/each}
      </div>
    {/if}
  </div>
{/snippet}

<div class="party" class:chatting={page.chat}>
  {#if page.tabs}
    <div class="tabs">
      {#each page.tabs as t}
        <button class:on={t.on} aria-pressed={t.on} onclick={() => press(t.id)}>
          {t.label}{#if t.new}<span class="new">{t.new}</span>{/if}
        </button>
      {/each}
    </div>
  {/if}
  {#if page.chat}
    <Chat c={page.chat} />
  {:else}
    <Form items={page.top} />
    {#if page.queue}
      <div class="card queue">
        <b class="heading">Up next</b>
        {#if page.queue.empty}<p class="muted small">{page.queue.empty}</p>{/if}
        {#each page.queue.rows as r (r.key)}{@render queued(r)}{/each}
        <div class="buttons">
          {#each page.queue.tools as b}<Button {b} small />{/each}
        </div>
        {#if page.queue.asked.length}
          <div class="asked">
            <span class="label">Asked for</span>
            {#if page.queue.add_all}<Button b={page.queue.add_all} small />{/if}
          </div>
          {#each page.queue.asked as r (r.key)}{@render queued(r)}{/each}
        {/if}
        <Form items={page.queue.auto} />
      </div>
    {/if}
    {#if page.rest}<Form items={page.rest} />{/if}
  {/if}
</div>

<style>
  .party { padding: 14px 16px 28px; display: flex; flex-direction: column; gap: 14px; }
  /* The chat fills the page: what's said scrolls, what you're saying stays. */
  .party.chatting { height: 100%; padding: 14px 16px 12px; }
  .tabs {
    flex: none; display: flex; gap: 4px; padding: 4px;
    background: var(--surface); border: 1px solid var(--line); border-radius: var(--r12, 12px);
  }
  .tabs button {
    flex: 1; display: flex; align-items: center; justify-content: center; gap: 8px;
    padding: 9px 0; border: none; border-radius: var(--r8, 8px); background: none;
    color: var(--muted); font: inherit; font-size: 14px; font-weight: 600;
  }
  .tabs button.on { background: var(--surface2); color: var(--text); }
  .new {
    font-size: 11px; line-height: 1.5; color: var(--on-accent); background: var(--accent);
    border-radius: var(--pill, 999px); padding: 0 7px;
  }
  .queue {
    display: flex; flex-direction: column; gap: 14px; padding: 14px;
    background: var(--surface); border: 1px solid var(--line); border-radius: var(--r12, 12px);
  }
  .queue p { margin: 0; }
  .heading { font-size: 16px; }
  .item { display: flex; flex-wrap: wrap; gap: 8px 12px; align-items: flex-start; }
  .thumb { width: 48px; flex: none; }
  .info { flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: flex-start; gap: 3px; }
  .info b { font-size: 15px; }
  .tiny { font-size: 12px; }
  .state { font-size: 12px; font-weight: 600; color: var(--muted); }
  button.state { background: none; border: none; padding: 0; font-family: inherit; text-align: left; text-decoration: underline dotted; }
  .good { color: var(--green); }
  .state.accent { color: var(--accent); }
  .state.error { color: var(--red); }
  .buttons { display: flex; flex-wrap: wrap; gap: 8px; }
  /* (Under the cover, the width of the box: they're all on a line.) */
  .item .buttons { flex-basis: 100%; }
  .order { flex: none; display: flex; flex-direction: column; gap: 6px; }
  .order button {
    width: 36px; height: 36px; border-radius: var(--r8, 8px); border: 1px solid var(--line);
    background: var(--surface2); color: var(--text); font: inherit; font-size: 16px;
  }
  .order button:disabled { opacity: 0.4; }
  .asked { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 32px; }
  .label { font-size: 12px; font-weight: 600; letter-spacing: 0.06em; text-transform: uppercase; color: var(--faint); }
</style>
