<script lang="ts">
  // A visual novel: what it is (VNDB's), the library, your VNDB list, and
  // its game (downloaded from GOG and played here; on Steam).
  import Button from "../lib/Button.svelte";
  import Form from "../lib/Form.svelte";
  import Notes from "../lib/Notes.svelte";
  import Poster from "../lib/Poster.svelte";
  import Select from "../lib/Select.svelte";
  import { press } from "../lib/api";

  let { page }: { page: any } = $props();

  let more = $state(false);
</script>

<div class="hero">
  <div class="head">
    <span class="cover"><Poster src={page.cover} radius={10} /></span>
    <span class="names">
      <b>{page.title}</b>
      {#if page.alt}<span>{page.alt}</span>{/if}
    </span>
  </div>
</div>

<div class="page">
  <p class="facts">{page.facts}</p>
  <div class="tags">
    {#each page.genres as g}<span class="genre">{g}</span>{/each}
    {#each page.links as l}<button class="link" onclick={() => press(l.id)}>{l.label}</button>{/each}
  </div>

  <div class="actions">
    {#if page.library.in}
      <span class="in">In your library</span>
      <Button b={page.library.remove} kind="secondary" small />
    {:else}
      <Button b={page.library.add} kind="primary" />
    {/if}
  </div>

  <div class="box">
    {#if page.list.labels}
      <div class="row2">
        <Select options={page.list.labels} />
        <Select options={page.list.votes} />
      </div>
    {/if}
    {#if page.list.days}<p class="faint small">{page.list.days}</p>{/if}
    {#if page.list.notes}<Notes notes={page.list.notes} />{/if}
    {#if page.list.note}<p class="muted small">{page.list.note}</p>{/if}
  </div>

  <h2>Play</h2>
  {#if page.played}<p class="muted small">{page.played}</p>{/if}
  {#each page.game as g}
    <div class="game">
      {#if g.progress !== undefined}
        <div class="bar"><span style="width: {Math.round(g.progress * 100)}%"></span></div>
      {/if}
      {#if g.buttons?.length || g.cancel}
        <div class="actions">
          {#each g.buttons ?? [] as b, i}<Button {b} kind={i === 0 ? "primary" : "secondary"} small={i > 0} />{/each}
          {#if g.cancel}<Button b={g.cancel} kind="secondary" small />{/if}
        </div>
      {/if}
      {#if g.text}<p class="small" class:error={g.error} class:muted={!g.error}>{g.text}</p>{/if}
      {#if g.items?.length}<Form items={g.items} />{/if}
    </div>
  {/each}

  {#if page.shops?.length}
    <Form items={page.shops} />
  {/if}

  {#if page.stores?.length}
    <h2>Where to buy</h2>
    <Form items={page.stores} />
  {/if}

  {#if page.patches?.length}
    <h2>Patches</h2>
    <Form items={page.patches} />
  {/if}

  {#if page.description}
    <div class="desc" class:more role="button" tabindex="0" onclick={() => (more = !more)} onkeydown={() => (more = !more)}>{page.description}</div>
  {/if}
</div>

<style>
  .hero { position: relative; height: 200px; overflow: hidden; background: linear-gradient(var(--surface), var(--bg)); }
  .head { position: absolute; left: 16px; right: 16px; bottom: 10px; display: flex; gap: 14px; align-items: flex-end; }
  .cover { width: 96px; flex: none; }
  .names { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .names b { font-size: 22px; line-height: 1.15; color: var(--strong); }
  .names span { font-size: 13px; color: var(--muted); }
  .page { padding: 10px 16px 28px; display: flex; flex-direction: column; gap: 12px; }
  .facts { margin: 0; font-size: 13px; color: var(--facts); }
  .tags { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  .genre { font-size: 12px; padding: 4px 10px; border-radius: var(--pill, 999px); background: rgba(255, 255, 255, 0.08); }
  .link { background: none; border: none; color: var(--accent); font: inherit; font-size: 13px; padding: 2px 4px; }
  .actions { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }
  .in { font-size: 12px; font-weight: 600; color: var(--on-status); background: var(--green); padding: 4px 10px; border-radius: var(--pill, 999px); }
  .box { background: var(--surface); border: 1px solid var(--line); border-radius: var(--r12, 12px); padding: 12px 14px; display: flex; flex-direction: column; gap: 8px; }
  .box p, .game p { margin: 0; }
  .row2 { display: grid; grid-template-columns: 3fr 2fr; gap: 8px; }
  h2 { margin: 8px 0 0; font-size: 17px; }
  .game { display: flex; flex-direction: column; gap: 8px; }
  .bar { height: 6px; border-radius: 3px; background: var(--surface2); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--accent-gradient); }
  .desc { color: var(--muted); font-size: 14px; line-height: 1.55; white-space: pre-line; display: -webkit-box; -webkit-line-clamp: 4; line-clamp: 4; -webkit-box-orient: vertical; overflow: hidden; }
  .desc.more { display: block; }
  .error { color: var(--red); }
  .small { font-size: 13px; }
</style>
