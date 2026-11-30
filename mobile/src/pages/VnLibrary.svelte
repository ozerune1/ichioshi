<script lang="ts">
  // The visual novel library: your active one (the ones you've added), or
  // with your VNDB list's and the games you own, by your list's label, or
  // by the store you own them on; the ones hidden apart.
  import Poster from "../lib/Poster.svelte";
  import { press } from "../lib/api";

  let { page }: { page: any } = $props();

  let search = $state("");
  let shown = $derived(
    page.list.filter((v: any) => !search || v.title.toLowerCase().includes(search.toLowerCase())),
  );
</script>

<div class="page">
  {#each page.errors as e}<p class="error small">{e}</p>{/each}
  {#if page.filters.length > 1}
    <div class="chips">
      {#each page.filters as f}
        <button class="chip" class:on={f.on} onclick={() => press(f.id)}>{f.label}</button>
      {/each}
    </div>
  {/if}
  {#if !page.list.length}
    <p class="muted center">{page.empty}</p>
  {:else}
    <input class="search" placeholder="Search your visual novels" bind:value={search} />
    <div class="grid">
      {#each shown as v (v.id)}
        <button class="card" onclick={() => press(v.open)}>
          <div class="cover">
            <Poster src={v.cover} />
            {#if v.status}<span class="status" style="background: var(--{v.status.key})">{v.status.name}</span>{/if}
          </div>
          <span class="t">{v.title}</span>
          <span class="m">{v.airing ?? v.facts}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .page { padding: 14px 16px 24px; }
  p { margin: 0 0 6px; }
  .center { text-align: center; margin-top: 18vh; }
  .error { color: var(--red); }
  .small { font-size: 13px; }
  .search { width: 100%; margin: 10px 0 4px; padding: 10px 14px; border-radius: 10px; border: 1px solid var(--line); background: var(--surface); color: var(--text); }
  .chips { display: flex; gap: 8px; overflow-x: auto; margin: 4px 0 4px; padding-bottom: 2px; }
  .chip { flex: none; font: inherit; font-size: 13px; padding: 6px 12px; border-radius: 999px; border: 1px solid var(--line); background: var(--surface); color: var(--muted); }
  .chip.on { background: var(--accent-gradient); color: white; border-color: transparent; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px 10px; margin-top: 14px; }
  .card { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 0; border: none; background: none; color: inherit; text-align: left; font: inherit; }
  .cover { position: relative; margin-bottom: 6px; }
  .status { position: absolute; left: 6px; top: 6px; font-size: 10px; font-weight: 600; color: white; padding: 2px 7px; border-radius: 999px; }
  .t { font-size: 13px; font-weight: 600; line-height: 1.25; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .m { font-size: 11px; color: var(--muted); }
</style>
