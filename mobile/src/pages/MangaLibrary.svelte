<script lang="ts">
  // The manga library: your manga as posters, by list status (or 18+ ones,
  // kept off your lists) and by type (manga, manhwa, manhua, one-shot).
  import Button from "../lib/Button.svelte";
  import Poster from "../lib/Poster.svelte";
  import LibrarySwitch from "../lib/LibrarySwitch.svelte";
  import ListTrouble from "../lib/ListTrouble.svelte";
  import { press } from "../lib/api";

  let { page }: { page: any } = $props();

  let search = $state("");
  // The status (or "hentai") shown, remembered apart from anime's.
  const KEY = $derived(`${page.noun}-library-filter`);
  function remembered(): string | null {
    try {
      return localStorage.getItem(KEY);
    } catch {
      return null;
    }
  }
  let only = $state<string | null>(remembered());
  function filter(k: string | null) {
    only = k;
    try {
      if (k) localStorage.setItem(KEY, k);
      else localStorage.removeItem(KEY);
    } catch {}
  }
  const statuses: [string, string][] = [
    ["watching", "Reading"],
    ["completed", "Completed"],
    ["planning", "Plan to read"],
    ["paused", "On hold"],
    ["dropped", "Dropped"],
  ];
  let filtering = $derived(
    (page.lists && !!only && statuses.some(([k]) => k === only)) || (page.adult_tab && only === "hentai"),
  );
  let tabs = $derived(page.lists || page.adult_tab);
  let type = $state<string | null>(null);
  let types = $derived(
    Object.entries(
      page.series.reduce((n: Record<string, number>, s: any) => {
        n[s.type] = (n[s.type] ?? 0) + 1;
        return n;
      }, {}),
    ) as [string, number][],
  );
  let counts = $derived(
    Object.fromEntries(statuses.map(([k]) => [k, page.series.filter((s: any) => s.status?.key === k).length])),
  );
  let shown = $derived(
    page.series.filter(
      (s: any) =>
        (!search || s.title.toLowerCase().includes(search.toLowerCase())) &&
        (!filtering || (only === "hentai" ? s.adult : s.status?.key === only)) &&
        (!type || s.type === type),
    ),
  );
</script>

<div class="page">
  <LibrarySwitch to_calendar={page.to_calendar} />
  <ListTrouble trouble={page.trouble} />
  <p class="muted small">{page.summary}</p>
  {#if !page.series.length}
    <div class="empty">
      <h2>Your {page.noun} library is empty</h2>
      <p class="muted">{page.noun === "novels" ? "Find light novels and web novels" : "Find manga, manhwa and manhua"} in Discover or Search, then add them to your library.</p>
      <Button b={page.discover} kind="primary" />
    </div>
  {:else}
    <input class="search" placeholder={`Search your ${page.noun}`} bind:value={search} />
    {#if tabs || types.length > 1}
      <div class="chips">
        {#if tabs}
          <button class="chip" class:on={!filtering} onclick={() => filter(null)}>All {page.series.length}</button>
        {/if}
        {#if page.lists}
          {#each statuses as [k, name]}
            {#if counts[k] || k !== "dropped"}
              <button class="chip" class:on={only === k} onclick={() => filter(k)}>{name} {counts[k]}</button>
            {/if}
          {/each}
        {/if}
        {#if page.adult_tab}
          <button class="chip" class:on={only === "hentai"} onclick={() => filter("hentai")}>
            Hentai {page.series.filter((s: any) => s.adult).length}
          </button>
        {/if}
        {#if types.length > 1}
          <select class="types" onchange={(e) => (type = (e.target as HTMLSelectElement).value || null)}>
            <option value="" selected={!type}>All types</option>
            {#each types as [t, n]}<option value={t} selected={type === t}>{t} {n}</option>{/each}
          </select>
        {/if}
      </div>
    {/if}
    {#if filtering && !shown.length}
      <p class="muted small none">{search ? "Nothing matches." : "Nothing with this status."}</p>
    {/if}
    <div class="grid">
      {#each shown as s (s.id)}
        <button class="card" onclick={() => press(s.open)}>
          <div class="cover">
            <Poster src={s.cover} />
            {#if s.status}<span class="status" style="--status: var(--{s.status.key})">{s.status.name}</span>{/if}
          </div>
          <span class="t">{s.title}</span>
          <span class="m">{s.line}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .page { padding: 14px 16px 24px; }
  p { margin: 0 0 6px; }
  .empty { text-align: center; margin-top: 18vh; display: flex; flex-direction: column; align-items: center; gap: 8px; }
  .search { width: 100%; margin: 10px 0 4px; padding: 10px 14px; border-radius: var(--r10, 10px); border: 1px solid var(--line); background: var(--surface); color: var(--text); }
  .chips { display: flex; gap: 8px; overflow-x: auto; margin: 14px 0 4px; padding-bottom: 2px; }
  .chip { flex: none; font: inherit; font-size: 13px; padding: 6px 12px; border-radius: var(--pill, 999px); border: 1px solid var(--line); background: var(--surface); color: var(--muted); }
  .chip.on { background: var(--accent-gradient); color: var(--on-accent); border-color: transparent; }
  .types { flex: none; font: inherit; font-size: 13px; padding: 7px 10px; border-radius: var(--pill, 999px); border: 1px solid var(--line); background: var(--surface); color: var(--text); }
  .none { margin-top: 18px; text-align: center; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px 10px; margin-top: 14px; }
  .card { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 0; border: none; background: none; color: inherit; text-align: left; font: inherit; }
  .cover { position: relative; margin-bottom: 6px; }
  .status { position: absolute; left: 6px; top: 6px; font-size: 10px; font-weight: 600; color: var(--on-status); padding: 2px 7px; border-radius: var(--pill, 999px); background: var(--status); }
  .t { font-size: 13px; font-weight: 600; line-height: 1.25; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .m { font-size: 11px; color: var(--muted); }
</style>
