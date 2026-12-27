<script lang="ts">
  // Discover: AniList's anime as you choose (the calendar is the
  // library's).
  import Field from "../lib/Field.svelte";
  import Button from "../lib/Button.svelte";
  import More from "../lib/More.svelte";
  import TriChips from "../lib/TriChips.svelte";
  import Poster from "../lib/Poster.svelte";
  import Select from "../lib/Select.svelte";
  import { press } from "../lib/api";

  let { page }: { page: any } = $props();

  // Genres, tags and lists: folded away until opened.
  let choosing = $state(false);
  let chosen = $derived(
    (page.scores?.picked ?? 0) +
      [...page.formats, ...page.genres, ...page.tags, ...page.lists].filter((c: any) => c.state).length,
  );
</script>

<div class="page">
  {#if page.sources}
    <div class="switch">
      {#each page.sources as s}
        <button class:on={s.on} onclick={() => !s.on && press(s.id)}>{s.label}</button>
      {/each}
    </div>
  {/if}

  {#if page.nh}
    <!-- nhentai's galleries (or VNDB's visual novels): sort, language, your words. -->
    <div class="filters">
      <Select options={page.sorts} label="Sort" />
      <Select options={page.languages} label="Language" />
    </div>
    <form class="bar" onsubmit={(e) => { e.preventDefault(); press(page.nh_go.id); }}>
      <div class="grow"><Field f={page.nh_query} hint={page.hint ?? "Search nhentai: words, tags, artist:name, -word"} /></div>
      <Button b={page.nh_go} kind="secondary" />
    </form>
    {#if page.vn}
      <!-- Visual novels: narrowed as anime are (dropdowns; chips tapped round). -->
      <button class="choose" class:open={choosing} onclick={() => (choosing = !choosing)}>
        <span>Rating, length, tags{page.vn.labels.length ? ", your list" : ""} & more</span>
        {#if page.vn.chosen}<span class="count">{page.vn.chosen}</span>{/if}
        <span class="caret">{choosing ? "▴" : "▾"}</span>
      </button>
      <button class="check" onclick={() => press(page.vn.on_sale.id)}>
        <span class="box" class:on={page.vn.on_sale.on}>{page.vn.on_sale.on ? "✓" : ""}</span>On sale
      </button>
      {#if choosing}
        <div class="choices">
          <div class="filters">
            <Select options={page.vn.ratings.min} label="Minimum rating" />
            <Select options={page.vn.ratings.max} label="Maximum rating" />
            <Select options={page.vn.olang} label="Original language" />
            <Select options={page.vn.dev} label="Development" />
          </div>
          <div class="filters">
            <Select options={page.vn.from} label="From" />
            <Select options={page.vn.to} label="To" />
          </div>
          <p class="label">Length</p>
          <TriChips options={page.vn.lengths} />
          <p class="label">Platforms</p>
          <TriChips options={page.vn.platforms} />
          <p class="label">Tags</p>
          <TriChips options={page.vn.tags} />
          <Field f={page.vn.tag_query} hint="Find a tag (e.g. Twins)" />
          {#if page.vn.found_tags.length}<TriChips options={page.vn.found_tags} />{/if}
          {#if page.vn.labels.length}
            <p class="label">Your VNDB list</p>
            <TriChips options={page.vn.labels} />
          {/if}
          <p class="faint small">Tap to include, tap again to exclude, and once more to clear.</p>
          {#if page.vn.clear}<button class="link" onclick={() => press(page.vn.clear)}>Clear choices</button>{/if}
        </div>
      {/if}
    {/if}
  {/if}

  {#if !page.nh}
  <div class="filters">
    <Select options={page.sorts} label="Sort" />
    {#if page.seasons}<Select options={page.seasons} label="Season" />{/if}
    {#if page.countries}<Select options={page.countries} label="From" />{/if}
    <Select options={page.years} label="Year" />
  </div>
  {#if page.shuffle}<button class="link" onclick={() => press(page.shuffle)}>Shuffle again</button>{/if}
  <button class="choose" class:open={choosing} onclick={() => (choosing = !choosing)}>
    <span>Score, types, genres, tags{page.lists.length ? " & your lists" : ""}</span>
    {#if chosen}<span class="count">{chosen}</span>{/if}
    <span class="caret">{choosing ? "▴" : "▾"}</span>
  </button>
  {#if choosing}
    <div class="choices">
      <div class="filters">
        <Select options={page.scores.min} label="Minimum score" />
        <Select options={page.scores.max} label="Maximum score" />
      </div>
      <p class="label">Types</p>
      <TriChips options={page.formats} />
      <p class="label">Genres</p>
      <TriChips options={page.genres} />
      <p class="label">Tags</p>
      {#if page.tags.length}<TriChips options={page.tags} />{/if}
      <Field f={page.tag_query} hint="Find a tag (e.g. Time Skip)" />
      {#if page.found_tags.length}<TriChips options={page.found_tags} />{/if}
      {#if page.tag_note}<p class="faint small">{page.tag_note}</p>{/if}
      {#if page.lists.length}
        <p class="label">Your lists</p>
        <TriChips options={page.lists} />
        {#if page.lists_note}<p class="faint small">{page.lists_note}</p>{/if}
      {/if}
      <p class="faint small">Tap to include, tap again to exclude, and once more to clear.</p>
      {#if page.clear}<button class="link" onclick={() => press(page.clear)}>Clear choices</button>{/if}
    </div>
  {/if}
  {/if}
  {#if page.state}
    <p class="state" class:error={page.state.error}>{page.state.text}</p>
    {#if page.state.retry}<button class="link" onclick={() => press(page.state.retry)}>Try again</button>{/if}
  {/if}
  <div class="grid">
    {#each page.list as m (m.id)}
      <button class="card" onclick={() => press(m.open)}>
        <div class="cover">
          <Poster src={m.cover} />
          <span class="badges">
            {#if m.status}<span class="pill" style="--status: var(--{m.status.key})">{m.status.name}</span>{/if}
            {#if m.in_library}<span class="pill" style="--status: var(--green)">In library</span>{/if}
          </span>
          {#if m.score}<span class="score">★ {m.score}%</span>{/if}
        </div>
        <span class="t">{m.title}</span>
        <span class="m">{m.facts}</span>
        {#if m.airing}<span class="air">{m.airing}</span>{:else if m.genres}<span class="m faint">{m.genres}</span>{/if}
      </button>
    {/each}
  </div>
  <More more={page.more} />
</div>

<style>
  .page { padding: 12px 16px 28px; display: flex; flex-direction: column; gap: 12px; }
  .switch { display: flex; gap: 4px; padding: 4px; border-radius: var(--r12, 12px); background: var(--surface); }
  .bar { display: flex; gap: 10px; align-items: flex-end; }
  .grow { flex: 1; min-width: 0; }
  .switch button { flex: 1; padding: 8px; border: none; border-radius: var(--r9, 9px); background: none; color: var(--muted); font: inherit; font-weight: 600; }
  .switch button.on { background: color-mix(in srgb, var(--accent) 22%, transparent); color: var(--text); }
  .filters { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .choose { display: flex; align-items: center; gap: 8px; padding: 10px 12px; border-radius: var(--r10, 10px); border: 1px solid var(--line); background: var(--surface); color: var(--text); font: inherit; font-size: 14px; }
  .choose span:first-child { flex: 1; text-align: left; }
  .count { font-size: 12px; font-weight: 600; color: var(--on-accent); background: var(--accent-gradient); border-radius: var(--pill, 999px); padding: 1px 8px; }
  .caret { color: var(--muted); }
  .choices { display: flex; flex-direction: column; gap: 8px; }
  .label { margin: 6px 0 0; font-size: 11px; font-weight: 600; letter-spacing: 0.04em; text-transform: uppercase; color: var(--faint); }
  .small { font-size: 12px; margin: 0; }
  .state { color: var(--muted); }
  .state.error { color: var(--red); }
  .link { align-self: flex-start; background: none; border: none; color: var(--accent); font: inherit; padding: 0; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px 10px; }
  .card { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 0; border: none; background: none; color: inherit; text-align: left; font: inherit; }
  .cover { position: relative; margin-bottom: 6px; }
  .badges { position: absolute; top: 6px; left: 6px; right: 6px; display: flex; flex-direction: column; gap: 4px; align-items: flex-start; }
  .pill { font-size: 10px; font-weight: 600; color: var(--on-status); padding: 2px 7px; border-radius: var(--pill, 999px); background: var(--status); }
  .score { position: absolute; left: 6px; bottom: 6px; font-size: 10px; font-weight: 600; color: var(--gold); background: color-mix(in srgb, var(--bg) 85%, transparent); padding: 2px 6px; border-radius: var(--pill, 999px); }
  .t { font-size: 13px; font-weight: 600; line-height: 1.25; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .m { font-size: 11px; color: var(--muted); }
  .faint { color: var(--faint); }
  .air { font-size: 11px; color: var(--accent); }
  .check { display: flex; align-items: center; gap: 10px; background: none; border: none; color: var(--text); font: inherit; padding: 0; }
  .box { width: 20px; height: 20px; border-radius: var(--r5, 5px); border: 1px solid var(--line); background: var(--surface2); display: grid; place-items: center; font-size: 13px; }
  .box.on { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
</style>
