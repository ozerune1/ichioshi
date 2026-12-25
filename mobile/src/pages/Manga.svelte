<script lang="ts">
  // A manga: what it is, the library, your lists, who made it, and what
  // AniList's users recommend.
  import Button from "../lib/Button.svelte";
  import Field from "../lib/Field.svelte";
  import Poster from "../lib/Poster.svelte";
  import Select from "../lib/Select.svelte";
  import { press } from "../lib/api";

  let { page }: { page: any } = $props();

  let more = $state(false);
  let lastId = 0;
  $effect(() => {
    if (page.id !== lastId) {
      lastId = page.id;
      more = false;
    }
  });
</script>

<div class="hero">
  {#if page.banner}<img class="banner" src={page.banner} alt="" />{/if}
  <div class="shade"></div>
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
      <span class="in">In your manga library</span>
      <Button b={page.library.remove} kind="secondary" small />
    {:else}
      <Button b={page.library.add} kind="primary" />
    {/if}
  </div>

  {#if page.lists}
    <div class="box lists">
      <div class="row2">
        <Select options={page.lists.status.length ? [{ label: "Add to list", on: !page.lists.key, id: null }, ...page.lists.status] : []} />
        {#if page.lists.score}<Select options={page.lists.score} />{/if}
      </div>
      {#if page.lists.progress}
        <div class="progress">
          <Button b={page.lists.progress.minus} small />
          <b>{page.lists.progress.text}</b>
          <Button b={page.lists.progress.plus} small />
          <span class="grow"></span>
          <Button b={page.lists.refresh} kind="link" small />
        </div>
      {/if}
      {#each page.lists.says as s}<p class="faint small">{s}</p>{/each}
    </div>
  {/if}

  {#if page.description}
    <div class="desc" class:more role="button" tabindex="0" onclick={() => (more = !more)} onkeydown={() => (more = !more)}>{page.description}</div>
  {/if}

  {#if page.staff.length}
    <h2>Made by</h2>
    <div class="staff">
      {#each page.staff as p}<p><b>{p.name}</b> <span class="muted">{p.role}</span></p>{/each}
    </div>
  {/if}

  <h2>{page.chapters.title} {#if page.chapters.note}<span class="muted small">{page.chapters.note}</span>{/if}</h2>
  {#if page.chapters.text}<p class="small" class:error={page.chapters.error} class:muted={!page.chapters.error}>{page.chapters.text}</p>{/if}
  <div class="actions">
    {#if page.chapters.continue}<Button b={page.chapters.continue} kind="primary" />{/if}
    {#if page.chapters.save_all}<Button b={page.chapters.save_all} kind="secondary" small />{/if}
    {#if page.chapters.save_unread}<Button b={page.chapters.save_unread} kind="secondary" small />{/if}
    {#if page.chapters.add_files}<Button b={page.chapters.add_files} kind="secondary" small />{/if}
    {#if page.chapters.refresh}<Button b={page.chapters.refresh} kind="link" small />{/if}
  </div>
  {#if page.chapters.list?.length}
    <div class="chapters">
      {#each page.chapters.list as c}
        <div class="chapter" class:read={c.read} class:child={c.child}>
          <button class="seen" class:on={c.read} onclick={() => press(c.mark)}
            aria-label={c.read ? "Read: tap to mark it not read" : "Mark it read"}>✓</button>
          {#if c.toggle}<button class="toggle" onclick={() => press(c.toggle)} aria-label={c.expanded ? "Hide its chapters" : "Show its chapters"}>{c.expanded ? "▾" : "▸"}</button>{/if}
          <button class="copen" onclick={() => press(c.open)}>
            <span class="cw"><span class="cl">{c.label}</span>{#if c.by}<span class="cb">{c.by}</span>{/if}</span>
            {#if c.state}<span class="cs" class:ext={c.external} class:done={c.read}>{c.state}</span>{/if}
            {#if c.saved}<span class="cs saved">{c.saved}</span>{/if}
          </button>
          {#if c.save}<button class="save" onclick={() => press(c.save)} aria-label="Save">↓</button>{/if}
          {#if c.delete}<button class="save del" onclick={() => press(c.delete)} aria-label="Delete it from this phone">🗑</button>{/if}
        </div>
      {/each}
    </div>
  {/if}
  {#if page.chapters.missing}<p class="muted small">{page.chapters.missing}</p>{/if}
  {#if page.chapters.folder}<p class="faint small">{page.chapters.folder}</p>{/if}

  {#if page.volumes}
  <h2>Volumes <span class="muted small">{page.volumes.note}</span></h2>
  <form class="vsearch" onsubmit={(e) => { e.preventDefault(); if (page.volumes.search.id) press(page.volumes.search.id); }}>
    <div class="grow"><Field f={page.volumes.query} hint="Search for its volumes" /></div>
    <Button b={page.volumes.search} kind="secondary" />
  </form>
  {#if page.volumes.text}<p class="small" class:error={page.volumes.error} class:muted={!page.volumes.error}>{page.volumes.text}</p>{/if}
  {#if page.volumes.list.length}
    <div class="chapters">
      {#each page.volumes.list as v}
        <button class="chapter copen" onclick={() => press(v.choose)}>
          <span class="cw"><span class="cl wrap">{v.title}</span><span class="cb">{v.facts}</span></span>
          <span class="cs ext">Choose files…</span>
        </button>
      {/each}
    </div>
  {/if}
  {/if}

  {#if page.recommended?.length}
    <h2>Recommended <span class="muted small">by AniList's users</span></h2>
    <div class="recs">
      {#each page.recommended as m (m.id)}
        <button class="rec" onclick={() => press(m.open)}>
          <span class="rcover">
            <Poster src={m.cover} />
            {#if m.in_library}<span class="pill">In library</span>{/if}
          </span>
          <span class="rt">{m.title}</span>
          <span class="rm">{m.facts}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .hero { position: relative; height: 230px; overflow: hidden; background: var(--surface); }
  .banner { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; }
  .shade { position: absolute; inset: 0; background: linear-gradient(color-mix(in srgb, var(--bg) 35%, transparent), color-mix(in srgb, var(--bg) 75%, transparent) 55%, var(--bg)); }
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
  .box p { margin: 0; }
  .lists .row2 { display: grid; grid-template-columns: 3fr 2fr; gap: 8px; }
  .progress { display: flex; align-items: center; gap: 10px; }
  .grow { flex: 1; }
  .desc { color: var(--muted); font-size: 14px; line-height: 1.55; white-space: pre-line; display: -webkit-box; -webkit-line-clamp: 4; line-clamp: 4; -webkit-box-orient: vertical; overflow: hidden; }
  .desc.more { display: block; }
  .staff p { margin: 0 0 4px; font-size: 14px; }
  .error { color: var(--red); }
  .chapters { display: flex; flex-direction: column; gap: 4px; }
  .chapter { display: flex; align-items: center; border-radius: var(--r10, 10px); background: var(--surface); }
  .copen { flex: 1; min-width: 0; display: flex; align-items: center; gap: 10px; padding: 9px 12px; border: none; background: none; color: var(--text); font: inherit; text-align: left; }
  .save { flex: none; width: 44px; align-self: stretch; border: none; border-left: 1px solid var(--line); background: none; color: var(--accent); font-size: 18px; }
  .del { color: var(--muted); font-size: 16px; }
  .toggle { flex: none; width: 40px; align-self: stretch; border: none; border-right: 1px solid var(--line); background: none; color: var(--accent); font-size: 16px; }
  .chapter.child { margin-left: 24px; }
  /* Read or not: tapped, marked the other way. */
  .seen { flex: none; width: 26px; height: 26px; margin-left: 10px; border-radius: 13px; border: 1px solid var(--line); background: var(--surface); color: var(--faint); font-size: 13px; font-weight: 700; padding: 0; }
  .seen.on { background: var(--green); border-color: var(--green); color: var(--bg); }
  .cs.saved { color: var(--green); }
  .vsearch { display: flex; gap: 10px; align-items: flex-end; }
  .cl.wrap { white-space: normal; font-size: 13px; }
  .chapter.read .cl { color: var(--muted); }
  .cw { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .cl { font-size: 14px; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .cb { font-size: 11px; color: var(--faint); }
  .cs { font-size: 11px; color: var(--gold); flex: none; }
  .cs.done { color: var(--green); }
  .cs.ext { color: var(--accent); }
  h2 { margin: 10px 0 0; display: flex; align-items: baseline; gap: 10px; flex-wrap: wrap; }
  .recs { display: flex; gap: 10px; overflow-x: auto; margin: 0 -16px; padding: 0 16px 4px; scrollbar-width: none; }
  .rec { flex: none; width: 112px; display: flex; flex-direction: column; gap: 2px; padding: 0; border: none; background: none; color: inherit; text-align: left; font: inherit; }
  .rcover { position: relative; margin-bottom: 4px; }
  .rcover .pill { position: absolute; top: 6px; left: 6px; font-size: 10px; font-weight: 600; color: var(--on-status); padding: 2px 7px; border-radius: var(--pill, 999px); background: var(--green); }
  .rt { font-size: 12px; font-weight: 600; line-height: 1.25; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .rm { font-size: 11px; color: var(--muted); }
</style>
