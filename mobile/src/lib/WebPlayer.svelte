<script lang="ts">
  // An episode from a site that plays it only in its own player (YouTube's
  // official channels), over everything: that player's page, served by the
  // core on this phone, in a frame. What the page says (how far it got, an
  // error) comes as messages; how far it got goes to the core every half
  // minute and as it's closed. At its end, the next episode (if autoplay's
  // on, the core says). An anime's trailer plays here too: nothing kept.
  // Its fullscreen fills only the web view: the app's told, and takes the
  // whole screen for it (the phone's bars hidden, sideways).
  import { onDestroy, onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { command } from "./api";
  import { app, say } from "./store.svelte";

  let { w }: { w: any } = $props();

  const src = $derived(`${w.url}?start=${Math.max(0, Math.floor(w.start ?? 0))}`);
  // (Only the page's own messages.)
  const origin = $derived(new URL(w.url).origin);

  let position = 0;
  let duration = 0;
  let savedAt = -1;
  let closed = false;
  // Its player's error, shown over it (the app's notes are under it).
  let error: string | null = $state(null);

  async function save(then: string | null) {
    if (w.trailer) return;
    if (duration <= 0 && then === null) return;
    savedAt = position;
    await command({ do: "played", id: w.id, episode: w.episode, position, duration, then });
  }

  /** Closed (by its button, Back, or its end: "auto"). */
  export async function close(then: string | null = null) {
    if (closed) return;
    closed = true;
    app.web = null;
    try {
      await save(then);
    } catch (err) {
      say(String(err));
    }
  }

  function heard(e: MessageEvent) {
    if (e.origin !== origin) return;
    const m = e.data?.ichioshi;
    if (!m || typeof m !== "object") return;
    if (typeof m.error === "number") {
      error = w.errors?.[String(m.error)] ?? w.error ?? "The site's player couldn't play this";
    }
    if (typeof m.duration === "number" && m.duration > 0) {
      position = Math.max(0, Number(m.position) || 0);
      duration = m.duration;
    }
    // (YouTube's player: 0 is its end.)
    if (m.state === 0) {
      position = duration;
      close("auto");
    }
  }

  // The page's in fullscreen: so is the app.
  let full = false;
  function fullscreen(on: boolean) {
    if (on === full) return;
    full = on;
    invoke("fullscreen", { on }).catch(() => {});
  }
  const fullscreenChanged = () => fullscreen(!!document.fullscreenElement);

  let timer: ReturnType<typeof setInterval> | undefined;
  onMount(() => {
    window.addEventListener("message", heard);
    document.addEventListener("fullscreenchange", fullscreenChanged);
    timer = setInterval(() => {
      if (duration > 0 && Math.abs(position - savedAt) >= 1) save(null).catch(() => {});
    }, 30000);
  });
  onDestroy(() => {
    window.removeEventListener("message", heard);
    document.removeEventListener("fullscreenchange", fullscreenChanged);
    // (Closed in fullscreen: out of it.)
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    fullscreen(false);
    clearInterval(timer);
    // (Another episode in its place: this one's progress kept.)
    if (!closed && duration > 0) save(null).catch(() => {});
  });
</script>

<div class="web" data-layer>
  <div class="top">
    <button class="close" onclick={() => close()} aria-label="Close">←</button>
    <span class="what"><b>{w.title}</b><span>{w.name} · on {w.site}</span></span>
  </div>
  {#if error}<p class="error">{error}</p>{/if}
  <iframe
    data-home
    title={w.title}
    {src}
    allow="autoplay; encrypted-media; fullscreen; picture-in-picture"
    allowfullscreen
  ></iframe>
</div>

<style>
  .web { position: fixed; inset: 0; z-index: 60; background: black; color: white; display: flex; flex-direction: column; }
  .top { display: flex; align-items: center; gap: 10px; padding: calc(env(safe-area-inset-top) + 6px) 10px 6px; background: color-mix(in srgb, var(--bg) 92%, transparent); flex: none; }
  .close { width: 40px; height: 40px; border-radius: 20px; border: none; background: none; color: white; font-size: 20px; flex: none; }
  .what { display: flex; flex-direction: column; min-width: 0; }
  .what b, .what span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .what span { font-size: 12px; color: var(--muted); }
  .error { margin: 0; padding: 8px 14px; font-size: 13px; background: color-mix(in srgb, var(--bg) 92%, transparent); color: var(--red); flex: none; }
  iframe { flex: 1; width: 100%; border: 0; padding-bottom: env(safe-area-inset-bottom); background: black; }
  iframe:fullscreen { padding: 0; }
</style>
