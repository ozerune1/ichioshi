<script lang="ts">
  // A manga chapter, over everything: a page at a time (tap a side or
  // swipe to turn, as the manga reads), two side by side, or down the
  // page. Its pages come from the core through "pages" addresses.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { press, typed } from "./api";

  let { r }: { r: any } = $props();

  const src = (n: number) => convertFileSrc(`${r.token}~${n}`, "pages");
  // The bars over the page: shown, or out of the way (a tap in the middle).
  let chrome = $state(true);

  let shown = $derived(
    r.count == null
      ? []
      : r.mode === "double"
        ? (r.rtl ? [r.at + 1, r.at] : [r.at, r.at + 1]).filter((i: number) => i < r.count)
        : [r.at],
  );
  // The pages after, fetched ahead.
  let ahead = $derived(
    r.count == null ? [] : [1, 2, 3].map((d) => r.at + d).filter((i: number) => i < r.count),
  );

  function side(left: boolean) {
    // Right to left: the left side is on.
    press(left === r.rtl ? r.on : r.back);
  }
  function tap(e: MouseEvent) {
    const w = (e.currentTarget as HTMLElement).clientWidth;
    if (e.clientX < w / 3) side(true);
    else if (e.clientX > (2 * w) / 3) side(false);
    else chrome = !chrome;
  }
  // A remote or keyboard on the page itself (not on a button in the
  // bars): left and right turn the page as it reads, centre shows or hides
  // the bars, up and down bring them back, or scroll a chapter read down
  // the page. On a button, the arrows move between buttons (dpad.ts).
  let readerEl: HTMLElement | undefined = $state();
  let pagesEl: HTMLElement | undefined = $state();
  function onPage() {
    const a = document.activeElement;
    // (Still on the page under the reader, just opened: the reader's own page now.)
    if (!a || !readerEl?.contains(a)) {
      (pagesEl ?? column)?.focus({ preventScroll: true });
      return true;
    }
    return a === pagesEl || a === column;
  }
  function key(e: KeyboardEvent) {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !onPage()) return;
    if (e.key === "Enter" || e.key === " ") {
      chrome = !chrome;
      e.preventDefault();
      return;
    }
    const up = e.key === "ArrowUp";
    const down = e.key === "ArrowDown";
    if (r.state || r.count == null) return;
    if (r.mode === "vertical") {
      if (!column || !(up || down)) return;
      if (down && column.scrollTop >= column.scrollHeight - column.clientHeight - 1) {
        // At the end: its buttons.
        column.querySelector<HTMLElement>(".end button")?.focus();
      } else if (up && column.scrollTop <= 0) {
        // At the top: the bars (dpad.ts moves on to them).
        if (chrome) return;
        chrome = true;
      } else {
        column.scrollBy({ top: (down ? 0.8 : -0.8) * column.clientHeight, behavior: "smooth" });
      }
      e.preventDefault();
    } else if (r.end) {
      return;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      side(e.key === "ArrowLeft");
      e.preventDefault();
    } else if ((up || down) && !chrome) {
      chrome = true;
      e.preventDefault();
    }
  }
  let startX = 0;
  function touchStart(e: TouchEvent) {
    startX = e.touches[0].clientX;
  }
  function touchEnd(e: TouchEvent) {
    const dx = e.changedTouches[0].clientX - startX;
    if (Math.abs(dx) < 50) return;
    // A swipe right shows what's to the left.
    side(dx > 0);
  }

  // Down the page: the page in the middle of the screen, told to the core.
  let column: HTMLElement | undefined = $state();
  let told = -1;
  function scrolled() {
    if (!column) return;
    const middle = column.scrollTop + column.clientHeight / 2;
    const imgs = column.querySelectorAll("img.page");
    let i = 0;
    for (; i < imgs.length; i++) {
      const el = imgs[i] as HTMLElement;
      if (el.offsetTop + el.offsetHeight > middle) break;
    }
    i = Math.min(i, imgs.length - 1);
    if (i !== told && i >= 0) {
      told = i;
      typed(r.go, String(i));
    }
  }
  // A chapter opened part-read, down the page: where it was left.
  let placed = "";
  $effect(() => {
    // (Or a watch party moved it.)
    const place = `${r.token}@${r.moves}`;
    if (r.mode !== "vertical" || !column || r.count == null || placed === place) return;
    placed = place;
    told = r.at;
    const img = column.querySelectorAll("img.page")[r.at] as HTMLElement | undefined;
    if (img && (r.at > 0 || r.moves > 0)) requestAnimationFrame(() => column && (column.scrollTop = img.offsetTop));
  });
</script>

<svelte:document onkeydown={key} />

<div class="reader" data-layer bind:this={readerEl}>
  {#if chrome}
    <div class="top">
      <button class="close" onclick={() => press(r.close)} aria-label="Close">←</button>
      <span class="what"><b>{r.title}</b><span>{r.chapter}{r.saved ? " · saved" : ""}</span></span>
      {#if r.count != null}<span class="count">{Math.min(r.at + 1, r.count)} / {r.count}</span>{/if}
    </div>
  {/if}

  {#if r.state}
    <div class="center">
      <p class:error={r.state.error}>{r.state.text}</p>
      {#if r.state.retry}<button class="btn" onclick={() => press(r.state.retry)}>Try again</button>{/if}
    </div>
  {:else if r.end && r.mode !== "vertical"}
    <div class="center">
      <h2>End of {r.chapter}</h2>
      {#if r.next}
        <button class="btn primary" onclick={() => press(r.next_chapter)}>{r.next} →</button>
      {:else}
        <p class="muted">There are no more chapters.</p>
      {/if}
      <button class="link" onclick={() => press(r.close)}>Back to the manga</button>
    </div>
  {:else if r.mode === "vertical"}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="column" bind:this={column} onscroll={scrolled} tabindex="0" data-home>
      {#each Array(r.count) as _, i (i)}
        <img class="page" src={src(i)} alt={`Page ${i + 1}`} loading={Math.abs(i - r.at) < 4 ? "eager" : "lazy"} />
      {/each}
      <div class="end">
        <h2>End of {r.chapter}</h2>
        {#if r.next}<button class="btn primary" onclick={() => press(r.next_chapter)}>{r.next} →</button>{/if}
        <button class="link" onclick={() => press(r.close)}>Back to the manga</button>
      </div>
    </div>
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions, a11y_no_noninteractive_tabindex -->
    <div class="pages" bind:this={pagesEl} onclick={tap} ontouchstart={touchStart} ontouchend={touchEnd} tabindex="0" data-home>
      {#each shown as i (i)}<img src={src(i)} alt={`Page ${i + 1}`} class:half={shown.length > 1} />{/each}
      {#each ahead as i (i)}<img class="ahead" src={src(i)} alt="" />{/each}
    </div>
  {/if}

  {#if chrome}
    <div class="tools">
      {#each r.modes as m}
        <button class="chip" class:on={m.on} onclick={() => press(m.id)}>{m.label}</button>
      {/each}
      {#if r.mode !== "vertical"}
        <button class="chip" onclick={() => press(r.flip)}>{r.rtl ? "Right to left" : "Left to right"}</button>
      {/if}
      <div class="chapters">
        <button class="chip" onclick={() => press(r.prev_chapter)}>‹ Previous chapter</button>
        <button class="chip" onclick={() => press(r.next_chapter)}>Next chapter ›</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .reader { position: fixed; inset: 0; z-index: 50; background: black; color: white; display: flex; flex-direction: column; }
  .top { display: flex; align-items: center; gap: 10px; padding: calc(env(safe-area-inset-top) + 6px) 10px 6px; background: color-mix(in srgb, var(--bg) 92%, transparent); flex: none; }
  .close { width: 40px; height: 40px; border-radius: 20px; border: none; background: none; color: white; font-size: 20px; flex: none; }
  .what { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .what b, .what span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .what span { font-size: 12px; color: var(--muted); }
  .count { font-size: 13px; color: var(--muted); flex: none; }
  .pages { flex: 1; min-height: 0; display: flex; align-items: center; justify-content: center; overflow: hidden; touch-action: pan-y; }
  .pages img { max-width: 100%; max-height: 100%; object-fit: contain; }
  .pages img.half { max-width: 50%; }
  .pages img.ahead { display: none; }
  .column { flex: 1; min-height: 0; overflow-y: auto; -webkit-overflow-scrolling: touch; }
  .column img { display: block; width: 100%; height: auto; min-height: 40vh; background: #111; }
  .column img[src] { min-height: 0; }
  .end, .center { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; padding: 40px 20px; text-align: center; }
  .center { flex: 1; }
  .error { color: var(--red); }
  .tools { display: flex; flex-wrap: wrap; justify-content: center; gap: 8px; padding: 8px 10px calc(env(safe-area-inset-bottom) + 8px); background: color-mix(in srgb, var(--bg) 92%, transparent); flex: none; }
  .chapters { display: flex; gap: 8px; }
  .chip { flex: none; font: inherit; font-size: 13px; padding: 7px 12px; border-radius: var(--pill, 999px); border: 1px solid var(--line); background: var(--surface); color: var(--muted); white-space: nowrap; }
  .chip.on { background: var(--accent-gradient); color: var(--on-accent); border-color: transparent; }
  .btn { font: inherit; font-size: 15px; padding: 10px 18px; border-radius: var(--r12, 12px); border: 1px solid var(--line); background: var(--surface); color: white; }
  .btn.primary { background: var(--accent-gradient); color: var(--on-accent); border-color: transparent; }
  .link { background: none; border: none; color: var(--accent); font: inherit; }
  h2 { margin: 0; }
</style>
