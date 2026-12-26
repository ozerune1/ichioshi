<script lang="ts">
  // The library's calendar (its kind's: episodes airing, chapters out,
  // releases): a week, a day at a time, each thing seen, out and not seen
  // yet, or still to come.
  import Poster from "../lib/Poster.svelte";
  import LibrarySwitch from "../lib/LibrarySwitch.svelte";
  import Button from "../lib/Button.svelte";
  import { press } from "../lib/api";
  import { say } from "../lib/store.svelte";

  let { page }: { page: any } = $props();

  // The day shown (today, or the week's first).
  let picked = $state<string | null>(null);
  let day = $derived(
    page.days.find((d: any) => d.date === picked) ?? page.days.find((d: any) => d.today) ?? page.days[0],
  );
  const go = (id: string) => {
    picked = null;
    press(id);
  };
</script>

<div class="page">
  <LibrarySwitch to_library={page.to_library} />

  <div class="week">
    <button class="arrow" onclick={() => go(page.previous)}>‹</button>
    <b>{page.range}</b>
    <button class="arrow" onclick={() => go(page.next)}>›</button>
  </div>
  <div class="days">
    {#each page.days as d (d.date)}
      <button class="day" class:on={d === day} class:today={d.today} onclick={() => (picked = d.date)}>
        <span class="wd">{d.weekday}</span>
        <span class="n">{d.day}</span>
        <span
          class="dot"
          class:busy={d.items.length > 0}
          class:new={d.items.some((a: any) => a.mark === "new")}
        ></span>
      </button>
    {/each}
  </div>
  <div class="options">
    {#if page.full}
      <button class="check" onclick={() => press(page.full.id)}>
        <span class="box" class:on={page.full.on}>{page.full.on ? "✓" : ""}</span>{page.full.label}
      </button>
    {:else}
      <span></span>
    {/if}
    {#if page.this_week}<button class="link" onclick={() => go(page.this_week)}>This week</button>{/if}
  </div>
  <p class="faint small">Showing {page.whose}</p>
  {#if page.legend.length}
    <div class="legend">
      {#each page.legend as l}
        <span class="key {l.mark}"><span class="swatch"></span>{l.text}</span>
      {/each}
    </div>
  {/if}
  {#each page.notes as n}<p class="faint small">{n}</p>{/each}
  {#if page.retry && !page.state}<button class="link" onclick={() => press(page.retry)}>Try again</button>{/if}

  {#if page.state}
    <p class="state" class:error={page.state.error}>{page.state.text}</p>
    {#if page.state.retry}<button class="link" onclick={() => press(page.state.retry)}>Try again</button>{/if}
  {:else if day}
    <h2>{day.long}</h2>
    {#if day.items.length === 0}<p class="muted">{page.empty_day}</p>{/if}
    {#each day.items as a}
      <div class="entry {a.mark}">
        <button class="open" onclick={() => press(a.open)}>
          <span class="thumb"><Poster src={a.cover} radius={6} /></span>
          <span class="info">
            {#if a.time}<span class="time">{a.time}</span>{/if}
            <b>{a.title}</b>
            <span class="what">
              {a.what}{#if a.status}{" · "}<span style="color: var(--{a.status.key})">{a.status.name}</span>{/if}
            </span>
            {#if a.detail}<span class="detail">{a.detail}</span>{/if}
            {#if a.badge}<span class="badge">{a.badge}</span>{/if}
          </span>
        </button>
        {#if a.play || a.get || a.state}
          <div class="do">
            {#if a.play}<Button b={a.play} small />{/if}
            {#if a.get}<Button b={a.get} small />{/if}
            {#if a.state?.why}
              <button class="went wrong" onclick={() => say(a.state.why)}>{a.state.text}</button>
            {:else if a.state}
              <span class="went">{a.state.text}</span>
            {/if}
          </div>
        {/if}
      </div>
    {/each}
  {/if}
</div>

<style>
  .page { padding: 12px 16px 28px; display: flex; flex-direction: column; gap: 12px; }
  /* The column's gap spaces it. */
  .page :global(.switch) { margin-bottom: 0; }
  .small { font-size: 12px; margin: 0; }
  .faint { color: var(--faint); }
  .muted { color: var(--muted); margin: 0; }
  .state { color: var(--muted); }
  .state.error { color: var(--red); }
  .link { align-self: flex-start; background: none; border: none; color: var(--accent); font: inherit; padding: 0; }
  .week { display: flex; align-items: center; gap: 8px; }
  .week b { flex: 1; text-align: center; font-size: 15px; }
  .arrow { width: 36px; height: 36px; border-radius: var(--r10, 10px); border: 1px solid var(--line); background: var(--surface); color: var(--text); font-size: 20px; }
  .days { display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px; }
  .day { display: flex; flex-direction: column; align-items: center; gap: 3px; padding: 8px 0; border-radius: var(--r10, 10px); border: 1px solid transparent; background: none; color: var(--text); font: inherit; }
  .day.on { background: color-mix(in srgb, var(--accent) 18%, transparent); border-color: color-mix(in srgb, var(--accent) 50%, transparent); }
  .day .wd { font-size: 11px; color: var(--muted); }
  .day .n { font-size: 16px; font-weight: 600; }
  .day.today .n { color: var(--accent); }
  .day .dot { width: 5px; height: 5px; border-radius: 3px; }
  .day .dot.busy { background: var(--accent); }
  .day .dot.new { background: var(--gold); }
  .options { display: flex; align-items: center; justify-content: space-between; }
  .check { display: flex; align-items: center; gap: 10px; background: none; border: none; color: var(--text); font: inherit; padding: 0; }
  .box { width: 20px; height: 20px; border-radius: var(--r5, 5px); border: 1px solid var(--line); background: var(--surface2); display: grid; place-items: center; font-size: 13px; }
  .box.on { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
  .legend { display: flex; flex-wrap: wrap; gap: 6px 14px; font-size: 12px; color: var(--muted); }
  .key { display: flex; align-items: center; gap: 6px; }
  .swatch { width: 8px; height: 8px; border-radius: 4px; }
  .key.seen .swatch { background: var(--green); }
  .key.new .swatch { background: var(--gold); }
  .key.coming .swatch { background: var(--accent); }
  .key.out .swatch { background: var(--faint); }
  h2 { margin: 8px 0 0; font-size: 16px; }
  .entry { display: flex; flex-direction: column; gap: 8px; padding: 8px; border-radius: var(--r10, 10px); border: 1px solid transparent; background: var(--surface); }
  .open { display: flex; gap: 10px; align-items: center; padding: 0; border: none; border-radius: var(--r8, 8px); background: none; color: inherit; font: inherit; text-align: left; }
  /* Under the words, beside the cover. */
  .do { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; padding-left: 54px; }
  .went { font-size: 12px; color: var(--muted); }
  .went.wrong { background: none; border: none; padding: 4px 0; font: inherit; font-size: 12px; color: var(--red); }
  .entry.new { border-color: color-mix(in srgb, var(--gold) 45%, transparent); }
  .entry.seen, .entry.out { background: none; }
  .thumb { width: 44px; flex: none; }
  .info { display: flex; flex-direction: column; gap: 1px; min-width: 0; }
  .info b { font-size: 14px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .seen .info b, .out .info b { color: var(--muted); }
  .time { font-size: 11px; font-weight: 600; color: var(--accent); }
  .seen .time { color: var(--green); }
  .new .time { color: var(--gold); }
  .out .time { color: var(--faint); }
  .what, .detail { font-size: 12px; color: var(--faint); }
  .badge { align-self: flex-start; margin-top: 3px; font-size: 10px; font-weight: 600; padding: 2px 7px; border-radius: var(--pill, 999px); color: var(--accent); background: color-mix(in srgb, var(--accent) 16%, transparent); }
  .seen .badge { color: var(--green); background: color-mix(in srgb, var(--green) 14%, transparent); }
  .new .badge { color: var(--gold); background: color-mix(in srgb, var(--gold) 14%, transparent); }
  .out .badge { color: var(--muted); background: var(--surface2); }
</style>
