<script lang="ts">
  // The app's frame: a bar on top (the page's name, a way back, search),
  // the page, and four tabs along the bottom.
  import { onBackButtonPress } from "@tauri-apps/api/app";
  import { app, start } from "./lib/store.svelte";
  import { back, dismissNote, goTab, type View } from "./lib/api";
  import { lights } from "./lib/theme";
  import Library from "./pages/Library.svelte";
  import More from "./pages/More.svelte";
  import Series from "./pages/Series.svelte";
  import Manga from "./pages/Manga.svelte";
  import MangaLibrary from "./pages/MangaLibrary.svelte";
  import Vn from "./pages/Vn.svelte";
  import VnLibrary from "./pages/VnLibrary.svelte";
  import Discover from "./pages/Discover.svelte";
  import Calendar from "./pages/Calendar.svelte";
  import Search from "./pages/Search.svelte";
  import Files from "./pages/Files.svelte";
  import Downloads from "./pages/Downloads.svelte";
  import Sections from "./pages/Sections.svelte";
  import Storage from "./pages/Storage.svelte";
  import Party from "./pages/Party.svelte";
  import { press } from "./lib/api";
  import Sheet from "./lib/Sheet.svelte";
  import Discussion from "./lib/Discussion.svelte";
  import Reader from "./lib/Reader.svelte";
  import NovelReader from "./lib/NovelReader.svelte";
  import WebPlayer from "./lib/WebPlayer.svelte";

  start();
  // (YouTube's player, when one's open.)
  let webPlayer: { close: (then?: string | null) => Promise<void> } | undefined = $state();
  // Back: out of fullscreen (YouTube's player's) first, then out of an open
  // settings group, then the app's own.
  function goBack() {
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    else if (app.web && webPlayer) webPlayer.close();
    else if (app.view?.novel) press(app.view.novel.close);
    else if (app.view?.reader) press(app.view.reader.close);
    else if (app.section && !app.view?.dialog) app.section = null;
    else back();
  }
  onBackButtonPress(goBack);

  const tabs: { key: View["tab"]; icon: string; name: string }[] = [
    { key: "library", icon: "▦", name: "Library" },
    { key: "discover", icon: "✦", name: "Discover" },
    { key: "downloads", icon: "↓", name: "Downloads" },
    { key: "more", icon: "☰", name: "More" },
  ];

  const names: Record<string, string> = {
    library: "Library",
    manga_library: "Library",
    vn_library: "Library",
    calendar: "Library",
    discover: "Discover",
    downloads: "Downloads",
    more: "More",
    search: "Search",
    files: "Choose files",
    remux: "Remux",
    playlist: "Playlist",
    storage: "Storage",
    party: "Watch party",
  };
  const deep = ["series", "manga", "vn", "files", "remux", "playlist", "storage", "party", "search"];

  let page = $derived(app.view?.page);
  let title = $derived(
    page?.kind === "series" || page?.kind === "manga" || page?.kind === "vn"
      ? page.title
      : page?.kind === "more" && app.section
        ? app.section.name
        : (names[page?.kind] ?? ""),
  );
  let deeper = $derived(deep.includes(page?.kind) || (page?.kind === "more" && !!app.section));
  // Pages of one kind (anime or manga) say which; their title picks another.
  let switchable = $derived(["library", "manga_library", "vn_library", "calendar", "discover", "search"].includes(page?.kind));
  let kinds = $state(false);
  function pickKind(id: string) {
    kinds = false;
    press(id);
  }
  let note = $derived(app.note ?? app.view?.note?.text ?? null);
  let noteError = $derived(!app.note && !!app.view?.note?.error);
  // The app's notes go after a while (errors stay longer).
  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  let lastNote: string | undefined;
  $effect(() => {
    const text = app.view?.note?.text;
    if (text === lastNote) return;
    lastNote = text;
    clearTimeout(noteTimer);
    if (text) {
      noteTimer = setTimeout(
        () => {
          if (app.view?.note?.text === text) dismissNote();
        },
        app.view?.note?.error ? 8000 : 4000,
      );
    }
  });

  // The picture some themes' backgrounds are lit by: the page's, or what's
  // next to watch; on pages without one, the last.
  let lit = $state<string | null>(null);
  $effect(() => {
    const art = page?.banner ?? page?.cover ?? page?.continue?.[0]?.art ?? page?.series?.[0]?.cover;
    if (typeof art === "string" && art) lit = art;
  });

  // Each page keeps where it was scrolled to.
  let scroller: HTMLElement | undefined = $state();
  const scrolled = new Map<string, number>();
  let key = $derived(page ? page.kind + (page.id ?? "") + (app.section?.key ?? "") : "");
  let lastKey = "";
  $effect(() => {
    const k = key;
    if (!scroller || k === lastKey) return;
    lastKey = k;
    const top = scrolled.get(k) ?? 0;
    requestAnimationFrame(() => scroller && (scroller.scrollTop = top));
  });
</script>

<div class="frame" data-page={page?.kind}>
  <!-- What a theme draws behind the page (themes.css). -->
  <div class="backdrop" aria-hidden="true">
    {#if lit && lights(app.view?.theme?.key)}<img src={lit} alt="" />{/if}
    <i></i><i></i><i></i>
  </div>
  <header>
    {#if deeper}
      <button class="icon" onclick={goBack} aria-label="Back">←</button>
    {:else}
      <span class="gap"></span>
    {/if}
    {#if switchable && app.view?.kind}
      <button class="title" onclick={() => (kinds = !kinds)} aria-expanded={kinds}>
        <h1>{title} · {app.view.kind.name}</h1>
        <span class="caret">{kinds ? "▴" : "▾"}</span>
      </button>
    {:else}
      <h1>{title}</h1>
    {/if}
    {#if ["library", "manga_library", "vn_library", "calendar", "discover"].includes(page?.kind)}
      <button class="icon" onclick={() => app.view && press(app.view.search)} aria-label="Search">⌕</button>
    {/if}
  </header>

  {#if kinds && switchable && app.view?.kind}
    <div class="kinds">
      {#each app.view.kind.choices as k (k.key)}
        <button class:on={k.on} onclick={() => pickKind(k.id)}>
          <span class="dot">{k.on ? "◉" : "○"}</span>{k.name}
        </button>
      {/each}
    </div>
  {/if}

  {#if note}
    <button class="note" class:error={noteError} onclick={() => (app.note ? (app.note = null) : dismissNote())}>
      <span class="dot"></span>{note}
    </button>
  {/if}

  <main data-start bind:this={scroller} onscroll={() => scroller && scrolled.set(key, scroller.scrollTop)}>
    {#if !page}
      <p class="muted center">Starting…</p>
    {:else if page.kind === "library"}
      <Library {page} />
    {:else if page.kind === "more"}
      <More {page} />
    {:else if page.kind === "series"}
      <Series {page} />
    {:else if page.kind === "manga"}
      <Manga {page} />
    {:else if page.kind === "manga_library"}
      <MangaLibrary {page} />
    {:else if page.kind === "vn"}
      <Vn {page} />
    {:else if page.kind === "vn_library"}
      <VnLibrary {page} />
    {:else if page.kind === "calendar"}
      <Calendar {page} />
    {:else if page.kind === "discover"}
      <Discover {page} />
    {:else if page.kind === "search"}
      <Search {page} />
    {:else if page.kind === "files"}
      <Files {page} />
    {:else if page.kind === "downloads"}
      <Downloads {page} />
    {:else if page.kind === "playlist" || page.kind === "remux"}
      <Sections {page} />
    {:else if page.kind === "storage"}
      <Storage {page} />
    {:else if page.kind === "party"}
      <Party {page} />
    {:else}
      <p class="muted center">{page.kind}: coming soon</p>
    {/if}
  </main>

  {#if app.view?.novel}
    <NovelReader n={app.view.novel} />
  {:else if app.view?.reader}
    <Reader r={app.view.reader} />
  {/if}
  {#if app.view?.discussion}
    <Discussion d={app.view.discussion} />
  {/if}
  {#if app.view?.dialog}
    <Sheet d={app.view.dialog} />
  {/if}
  {#if app.web}
    {#key app.web}
      <WebPlayer w={app.web} bind:this={webPlayer} />
    {/key}
  {/if}

  <nav>
    {#each tabs as t}
      <button
        class="tab"
        class:on={app.view?.tab === t.key}
        onclick={() => {
          app.section = null;
          goTab(t.key);
        }}
      >
        <span class="pill">
          <span class="ti">{t.icon}</span>
          {#if t.key === "downloads" && (app.view?.downloading ?? 0) > 0}
            <span class="badge">{app.view?.downloading}</span>
          {:else if t.key === "more" && (app.view?.said ?? 0) > 0}
            <span class="badge">{app.view?.said}</span>
          {/if}
        </span>
        <span class="tn">{t.name}</span>
      </button>
    {/each}
  </nav>
</div>

<style>
  .backdrop { display: none; }
  .frame { display: flex; flex-direction: column; height: 100%; }
  header {
    display: flex; align-items: center; gap: 4px;
    height: 56px; padding: 0 8px; background: var(--bars); flex: none;
  }
  header h1 {
    font-size: 20px; font-weight: 700; margin: 0;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; flex: 1;
  }
  .gap { width: 8px; }
  .title {
    display: flex; align-items: center; gap: 6px; flex: 1; min-width: 0;
    background: none; border: none; padding: 0; color: var(--text); font: inherit; text-align: left;
  }
  .title h1 { flex: 0 1 auto; }
  .caret { color: var(--muted); font-size: 15px; flex: none; }
  .kinds { display: flex; flex-direction: column; background: var(--raised, var(--surface)); border-bottom: 1px solid var(--line); flex: none; }
  .kinds button {
    display: flex; align-items: center; gap: 12px; padding: 13px 20px;
    background: none; border: none; color: var(--text); font: inherit; font-size: 16px; text-align: left;
  }
  .kinds button.on { font-weight: 600; }
  .kinds .dot { color: var(--muted); }
  .kinds button.on .dot { color: var(--accent); }
  .icon {
    width: 40px; height: 40px; border-radius: 20px; border: none;
    background: none; color: var(--text); font-size: 20px;
  }
  .icon:active { background: var(--surface2); }
  main {
    flex: 1; overflow-y: auto; overflow-x: hidden;
    -webkit-overflow-scrolling: touch; overscroll-behavior: contain;
  }
  .center { text-align: center; margin-top: 30vh; }
  nav {
    display: flex; flex: none; background: var(--bars);
    border-top: 1px solid var(--line); padding: 2px 4px;
  }
  .tab {
    flex: 1; display: flex; flex-direction: column; align-items: center; gap: 4px;
    padding: 8px 0; border: none; background: none; color: var(--muted);
    font: inherit; font-size: 12px; font-weight: 500;
  }
  .tab .pill {
    display: flex; align-items: center; gap: 4px;
    padding: 4px 18px; border-radius: var(--pill, 999px);
  }
  .tab .ti { font-size: 18px; line-height: 1; }
  .tab.on { color: var(--text); font-weight: 600; }
  .tab.on .pill { background: color-mix(in srgb, var(--accent) 18%, transparent); }
  .tab.on .ti { color: var(--accent); }
  .badge {
    font-size: 10px; font-weight: 600; color: var(--text);
    background: color-mix(in srgb, var(--accent) 60%, transparent); border-radius: var(--pill, 999px); padding: 0 5px;
  }
  .note {
    position: fixed; left: 12px; right: 12px; top: calc(56px + 8px); z-index: 20;
    display: flex; align-items: center; gap: 10px; text-align: left;
    background: var(--raised, var(--surface2)); color: var(--text); border: 1px solid var(--line);
    border-radius: var(--r10, 10px); padding: 10px 14px; font: inherit; font-size: 13px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  }
  .note .dot { width: 8px; height: 8px; border-radius: 4px; background: var(--green); flex: none; }
  .note.error .dot { background: var(--red); }

  /* On a TV (lib/tv.ts): the tabs as a rail down the left side, the bar
     and the page to its right, clear of the screen's edges (which some
     TVs cut off). */
  :global(html.tv) .frame {
    display: grid; grid-template-columns: auto 1fr; grid-template-rows: auto auto 1fr;
    padding: 12px 24px 12px 0;
  }
  :global(html.tv) header { grid-column: 2; grid-row: 1; background: none; }
  :global(html.tv) .kinds { grid-column: 2; grid-row: 2; }
  :global(html.tv) main { grid-column: 2; grid-row: 3; min-height: 0; }
  :global(html.tv) nav {
    grid-column: 1; grid-row: 1 / -1; flex-direction: column; gap: 6px;
    border-top: none; border-right: 1px solid var(--line); padding: 8px 10px 8px 24px;
  }
  :global(html.tv) .tab { flex: none; padding: 6px 0; }
  :global(html.tv) .tab .pill { padding: 6px 20px; }
  :global(html.tv) .note { left: 120px; right: 24px; }
</style>
