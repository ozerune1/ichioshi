<script lang="ts">
  // The visual novel library: yours, your VNDB list's and the games you
  // own, by your list's label (or owned).
  import Poster from "../lib/Poster.svelte";
  import LibrarySwitch from "../lib/LibrarySwitch.svelte";
  import { press } from "../lib/api";
  import { showing } from "../lib/pick";

  let { page }: { page: any } = $props();

  let search = $state("");
  // The chosen group, when it has choices to pick from.
  let picking = $derived(page.filters.find((f: any) => f.on && f.choices?.length > 1));
  let shown = $derived(
    page.list.filter((v: any) => !search || v.title.toLowerCase().includes(search.toLowerCase())),
  );
</script>

<div class="page">
  <LibrarySwitch to_calendar={page.to_calendar} />
  {#each page.errors as e}<p class="error small">{e}</p>{/each}
  <!-- Its groups as chips (Library, Owned, VNDB list); the chosen one's
       choices (a store, a label), when it has several, beside them. -->
  {#if page.filters.length > 1 || picking}
    <div class="chips">
      {#each page.filters as f}
        <button class="chip" class:on={f.on} onclick={() => press(f.id)}>{f.label}</button>
      {/each}
      {#if picking}
        <select
          class="pick"
          {@attach showing(picking.choices)}
          onchange={(e) => {
            const id = picking.choices[(e.target as HTMLSelectElement).selectedIndex]?.id;
            if (id) press(id);
          }}
        >
          {#each picking.choices as c}<option selected={c.on}>{c.label}</option>{/each}
        </select>
      {/if}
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
            {#if v.status}<span class="status" style="--status: var(--{v.status.key})">{v.status.name}</span>{/if}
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
  .search { width: 100%; margin: 10px 0 4px; padding: 10px 14px; border-radius: var(--r10, 10px); border: 1px solid var(--line); background: var(--surface); color: var(--text); }
  .chips { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin: 4px 0 4px; }
  .pick {
    flex: 1 1 110px; min-width: 0; max-width: 200px; font: inherit; font-size: 13px; padding: 6px 28px 6px 12px;
    border-radius: var(--pill, 999px); border: 1px solid var(--line); color: var(--text); appearance: none;
    background: var(--surface) url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='6'%3E%3Cpath d='M1 1l4 4 4-4' stroke='%23999' stroke-width='1.5' fill='none'/%3E%3C/svg%3E") no-repeat right 12px center;
  }
  .chip { flex: none; font: inherit; font-size: 13px; padding: 6px 12px; border-radius: var(--pill, 999px); border: 1px solid var(--line); background: var(--surface); color: var(--muted); }
  .chip.on { background: var(--accent-gradient); color: var(--on-accent); border-color: transparent; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px 10px; margin-top: 14px; }
  .card { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 0; border: none; background: none; color: inherit; text-align: left; font: inherit; }
  .cover { position: relative; margin-bottom: 6px; }
  .status { position: absolute; left: 6px; top: 6px; font-size: 10px; font-weight: 600; color: var(--on-status); padding: 2px 7px; border-radius: var(--pill, 999px); background: var(--status); }
  .t { font-size: 13px; font-weight: 600; line-height: 1.25; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .m { font-size: 11px; color: var(--muted); }
</style>
