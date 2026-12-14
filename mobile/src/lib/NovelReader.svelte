<script lang="ts">
  // A novel's volume, over everything: a part of it down the screen, set
  // in the app's own type at the size you choose (the book's own styles
  // left out), its pictures through "pages" addresses. Where you scroll to
  // goes back to the core; opened (or another part, another size), the
  // text goes to where you were.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { tick } from "svelte";
  import { press, typed } from "./api";
  import Button from "./Button.svelte";

  let { n }: { n: any } = $props();

  const src = (i: number) => convertFileSrc(`${n.token}~${i}`, "pages");
  let scroller: HTMLElement | undefined = $state();
  // The bars: shown, or out of the way (a tap on the text).
  let chrome = $state(true);

  // Put where it was, once per place (a part opened, a size chosen).
  let placed = "";
  $effect(() => {
    const place = n.place;
    const spot = n.spot;
    if (place === placed || !scroller || n.contents_open) return;
    placed = place;
    tick().then(() => {
      if (!scroller) return;
      const room = scroller.scrollHeight - scroller.clientHeight;
      scroller.scrollTop = room > 0 ? spot * room : 0;
    });
  });

  // Where you are, told now and then (not on every pixel).
  let timer: ReturnType<typeof setTimeout> | undefined;
  function scrolled() {
    if (timer) return;
    timer = setTimeout(() => {
      timer = undefined;
      if (!scroller) return;
      const room = scroller.scrollHeight - scroller.clientHeight;
      typed(n.report, String(room > 0 ? scroller.scrollTop / room : 1));
    }, 700);
  }

  // A remote or keyboard on the text (not on a button in the bars): up and
  // down scroll most of a screen, centre shows or hides the bars. At the
  // end, down goes to the next part's button; at the top, up to the bars.
  let novelEl: HTMLElement | undefined = $state();
  function key(e: KeyboardEvent) {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !scroller) return;
    const a = document.activeElement;
    if (a && novelEl?.contains(a) && a !== scroller) return;
    // (Still on the page under the reader, just opened: the text now.)
    if (a !== scroller) scroller.focus({ preventScroll: true });
    if (e.key === "Enter" || e.key === " ") {
      chrome = !chrome;
      e.preventDefault();
      return;
    }
    const up = e.key === "ArrowUp";
    const down = e.key === "ArrowDown";
    if (!up && !down) return;
    if (down && scroller.scrollTop >= scroller.scrollHeight - scroller.clientHeight - 1) {
      scroller.querySelector<HTMLElement>(".on button")?.focus();
    } else if (up && scroller.scrollTop <= 0) {
      if (chrome) return;
      chrome = true;
    } else {
      scroller.scrollBy({ top: (down ? 0.8 : -0.8) * scroller.clientHeight, behavior: "smooth" });
    }
    e.preventDefault();
  }
</script>

<svelte:document onkeydown={key} />

<div class="novel" data-layer bind:this={novelEl}>
  {#if chrome}
    <div class="bar">
      <button class="back" onclick={() => press(n.close)} aria-label="Close">←</button>
      <div class="what">
        <span class="title">{n.title}</span>
        <span class="part">{n.part} · {n.at} / {n.of}</span>
      </div>
      <Button b={n.toggle_contents} kind="secondary" small />
    </div>
  {/if}
  {#if n.contents_open}
    <div class="contents">
      {#each n.contents as c}
        <button class="entry" class:here={c.here} onclick={() => press(c.id)}>{c.name}</button>
      {:else}
        <p class="muted">The book has no contents to go by.</p>
      {/each}
    </div>
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions, a11y_no_noninteractive_tabindex -->
    <div class="text" bind:this={scroller} onscroll={scrolled} onclick={() => (chrome = !chrome)} tabindex="0" data-home
      style="font-size: {n.size}px">
      <div class="measure">
        {#if n.error}<p class="error">Couldn't read this part: {n.error}</p>{/if}
        {#each n.blocks as b}
          {#if b.k === "p"}
            <p>{#each b.s as s}{#if s.img != null}<img class="glyph" src={src(s.img)} alt="" />{:else if s.b && s.i}<b><i>{s.t}</i></b>{:else if s.b}<b>{s.t}</b>{:else if s.i}<i>{s.t}</i>{:else}{s.t}{/if}{/each}</p>
          {:else if b.k === "h"}
            <h3 class="h{b.l}">{#each b.s as s}{#if s.img != null}<img class="glyph" src={src(s.img)} alt="" />{:else if s.i}<i>{s.t}</i>{:else}{s.t}{/if}{/each}</h3>
          {:else if b.k === "q"}
            <blockquote>{#each b.s as s}{#if s.img != null}<img class="glyph" src={src(s.img)} alt="" />{:else if s.b}<b>{s.t}</b>{:else if s.i}<i>{s.t}</i>{:else}{s.t}{/if}{/each}</blockquote>
          {:else if b.k === "hr"}
            <div class="rule">⁂</div>
          {:else if b.k === "img" && b.n != null}
            <img src={src(b.n)} alt="" loading="lazy" />
          {/if}
        {/each}
        <div class="on" onclick={(e) => e.stopPropagation()} role="presentation">
          <Button b={n.next} kind="primary" />
        </div>
      </div>
    </div>
  {/if}
  {#if chrome}
    <div class="tools">
      <Button b={n.prev} kind="secondary" small />
      <span class="grow"></span>
      <Button b={n.smaller} kind="secondary" small />
      <Button b={n.bigger} kind="secondary" small />
    </div>
  {/if}
</div>

<style>
  .novel { position: fixed; inset: 0; z-index: 50; background: var(--bg); color: var(--text); display: flex; flex-direction: column; }
  .bar { display: flex; align-items: center; gap: 10px; padding: calc(env(safe-area-inset-top) + 6px) 10px 6px; background: var(--sidebar, #11141b); flex: none; }
  .back { background: none; border: none; color: var(--text); font-size: 20px; padding: 6px 10px; }
  .what { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .title { font-size: 14px; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .part { font-size: 12px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .text { flex: 1; min-height: 0; overflow-y: auto; -webkit-overflow-scrolling: touch; }
  .measure { max-width: 40em; margin: 0 auto; padding: 20px 18px 40px; font-family: "Noto Serif", Georgia, serif; line-height: 1.65; }
  .measure p { margin: 0 0 0.9em; white-space: pre-line; }
  .measure h3 { font-family: inherit; line-height: 1.3; margin: 1.2em 0 0.6em; }
  .measure .h1 { font-size: 1.6em; }
  .measure .h2 { font-size: 1.4em; }
  .measure .h3 { font-size: 1.25em; }
  .measure .h4, .measure .h5, .measure .h6 { font-size: 1.1em; }
  blockquote { margin: 0 0 0.9em; padding-left: 1em; color: var(--muted); border-left: 2px solid var(--line); white-space: pre-line; }
  .rule { text-align: center; color: var(--faint); margin: 1em 0; }
  img { display: block; max-width: 100%; max-height: 85vh; margin: 1em auto; }
  /* A book's symbol in a line ("♪"), as tall as its text. */
  img.glyph { display: inline; height: 1em; width: auto; max-width: none; margin: 0 0.05em; vertical-align: -0.15em; }
  .error { color: var(--red, #f87171); }
  /* (The app's type, not the book's.) */
  .on { display: flex; justify-content: center; margin-top: 2em; font-family: var(--font-ui, Inter, system-ui, sans-serif); line-height: normal; }
  .contents { flex: 1; min-height: 0; overflow-y: auto; padding: 12px; display: flex; flex-direction: column; gap: 4px; }
  .entry { text-align: left; background: var(--surface); color: var(--text); border: none; border-radius: 8px; padding: 12px; font-size: 15px; }
  .entry.here { color: var(--accent); font-weight: 600; background: var(--surface2); }
  .tools { display: flex; gap: 8px; align-items: center; padding: 8px 10px calc(env(safe-area-inset-bottom) + 8px); background: var(--sidebar, #11141b); flex: none; }
  .grow { flex: 1; }
</style>
