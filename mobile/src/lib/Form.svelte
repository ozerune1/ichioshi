<script lang="ts">
  // Settings items from the view: text, choices, fields, switches,
  // buttons, links, text to copy, and boxes of them.
  import Button from "./Button.svelte";
  import Field from "./Field.svelte";
  import Self from "./Form.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { press, typed } from "./api";
  import { showing } from "./pick";
  import { say } from "./store.svelte";

  let { items }: { items: any[] } = $props();

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const t = document.createElement("textarea");
      t.value = text;
      document.body.appendChild(t);
      t.select();
      document.execCommand("copy");
      t.remove();
    }
    say("Copied");
  }

  // The phone's camera reads another device's QR code (Google's code
  // scanner): its code is typed in, then the button's done.
  async function scan(it: { set: string; then: string }) {
    try {
      const r: any = await invoke("scan_code");
      if (r?.cancelled || !r?.code) return;
      await typed(it.set, r.code);
      await press(it.then);
    } catch (err) {
      say(String(err));
    }
  }
</script>

<div class="form">
  {#each items as it}
    {#if it.t === "text"}
      <p class="text {it.tone ?? ''}">{it.text}</p>
    {:else if it.t === "heading"}
      <div class="heading">
        <b>{it.text}</b>
        {#if it.sub}<span class="muted small">{it.sub}</span>{/if}
      </div>
    {:else if it.t === "chips"}
      <div class="chips">
        {#each it.options as o}
          <button class="chip" class:on={o.on} onclick={() => press(o.id)}>{o.label}</button>
        {/each}
      </div>
    {:else if it.t === "field"}
      <Field f={it} label={it.label} hint={it.hint} secret={it.secret} />
    {:else if it.t === "check"}
      <button class="check" onclick={() => press(it.id)}>
        <span class="switch" class:on={it.on}><span></span></span>
        <span>{it.label}</span>
      </button>
    {:else if it.t === "select"}
      <label class="select">
        <span class="name">{it.label}</span>
        <select {@attach showing(it.options)} onchange={(e) => press(it.options[(e.target as HTMLSelectElement).selectedIndex].id)}>
          {#each it.options as o}
            <option selected={o.on}>{o.label}</option>
          {/each}
        </select>
      </label>
    {:else if it.t === "buttons"}
      <div class="buttons">
        {#each it.buttons as b, i}
          <Button {b} small={it.small} kind={b.kind ?? (it.primary && i === 0 ? "primary" : "secondary")} />
        {/each}
      </div>
    {:else if it.t === "link"}
      <div class="linkrow">
        <button class="link" onclick={() => press(it.id)}>{it.label}</button>
        {#if it.price}
          <span class="price">
            {#if it.price.was}<del>{it.price.was}</del>{/if}
            <b class:sale={it.price.was}>{it.price.now}</b>
            {#if it.price.off}<span class="off">{it.price.off}</span>{/if}
          </span>
        {/if}
      </div>
    {:else if it.t === "qr"}
      <!-- A QR code the core drew (an SVG of squares, nothing else). -->
      <div class="qr">{@html it.svg}</div>
    {:else if it.t === "scan"}
      <button class="link" onclick={() => scan(it)}>{it.label}</button>
    {:else if it.t === "bigcode"}
      <div class="bigcode">
        <span>{it.value}</span>
        <button class="link" onclick={() => copy(it.value)}>Copy</button>
      </div>
    {:else if it.t === "copy"}
      <div class="copy">
        <code>{it.value}</code>
        <button class="link" onclick={() => copy(it.value)}>Copy</button>
      </div>
    {:else if it.t === "radios"}
      <div class="radios">
        {#each it.options as o}
          <button class="radio" class:on={o.on} class:off={!o.id} onclick={() => o.id && press(o.id)}>
            <span class="dot" class:on={o.on}></span>
            <span class="what"><span>{o.label}</span>{#if o.note}<span class="note">{o.note}</span>{/if}</span>
          </button>
        {/each}
      </div>
    {:else if it.t === "progress"}
      <span class="bar"><span style="width: {Math.round(it.value * 100)}%"></span></span>
    {:else if it.t === "themes"}
      <!-- (Each a picture of the app in it: scripts/theme-pictures.mjs.) -->
      <div class="themes">
        {#each it.options as o (o.key)}
          <button class="theme" class:on={o.on} onclick={() => press(o.id)} aria-pressed={o.on}>
            <img src="/themes/{o.key}.webp" alt="" width="360" height="640" loading="lazy" />
            <b>{o.name}{#if o.on}<span class="mark">✓</span>{/if}</b>
            <span class="like">{o.about}</span>
          </button>
        {/each}
      </div>
    {:else if it.t === "box"}
      <div class="box"><Self items={it.items} /></div>
    {/if}
  {/each}
</div>

<style>
  .form { display: flex; flex-direction: column; gap: 14px; }
  .text { margin: 0; font-size: 14px; white-space: pre-line; }
  .text.muted { color: var(--muted); font-size: 13px; }
  .text.faint { color: var(--faint); font-size: 12px; }
  .text.good { color: var(--green); }
  .text.warn { color: var(--gold); }
  .text.error { color: var(--red); }
  .bar { display: block; height: 6px; border-radius: 3px; background: var(--surface2); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--accent); transition: width 0.3s; }
  .heading { display: flex; flex-direction: column; gap: 2px; }
  .heading b { font-size: 16px; }
  .chips { display: flex; flex-wrap: wrap; gap: 8px; }
  .chip {
    font: inherit; font-size: 13px; font-weight: 500; padding: 8px 14px; border-radius: var(--pill, 999px);
    border: 1px solid var(--line); background: var(--surface); color: var(--muted);
  }
  .chip.on { background: var(--accent-gradient); color: var(--on-accent); border-color: transparent; }
  .check {
    display: flex; align-items: center; gap: 12px; text-align: left;
    background: none; border: none; color: var(--text); font: inherit; padding: 2px 0;
  }
  .switch { flex: none; width: 40px; height: 24px; border-radius: var(--r12, 12px); background: var(--surface2); border: 1px solid var(--line); position: relative; }
  .switch span { position: absolute; top: 3px; left: 3px; width: 16px; height: 16px; border-radius: var(--r8, 8px); background: var(--muted); transition: left 0.15s; }
  .switch.on { background: var(--accent); border-color: var(--accent); }
  .switch.on span { left: 19px; background: white; }
  .select { display: flex; flex-direction: column; gap: 6px; }
  .name { font-size: 13px; color: var(--muted); }
  select {
    padding: 12px 14px; border-radius: var(--r10, 10px); border: 1px solid var(--line);
    background: var(--bg); color: var(--text); font-size: 15px;
  }
  .buttons { display: flex; flex-wrap: wrap; gap: 10px; }
  .linkrow { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 10px; }
  .price { font-size: 13px; display: inline-flex; gap: 6px; align-items: baseline; }
  .price del { color: var(--muted); }
  .price b { font-weight: 600; }
  .price b.sale, .price .off { color: var(--green); }
  .price .off { font-weight: 600; }
  .link { align-self: flex-start; background: none; border: none; color: var(--accent); font: inherit; font-size: 14px; padding: 2px 0; text-align: left; }
  .copy { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  .qr { align-self: flex-start; background: white; padding: 10px; border-radius: var(--r10, 10px); line-height: 0; }
  .qr :global(svg) { width: 200px; height: 200px; }
  .bigcode { display: flex; align-items: center; gap: 18px; }
  .bigcode span { font-family: ui-monospace, monospace; font-size: 40px; font-weight: 700; letter-spacing: 0.2em; }
  code { font-family: ui-monospace, monospace; font-size: 13px; background: var(--surface2); padding: 4px 8px; border-radius: var(--r6, 6px); }
  .box { background: var(--surface); border: 1px solid var(--line); border-radius: var(--r12, 12px); padding: 14px; }
  .text.accent { color: var(--accent); }
  .themes { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 20px 14px; }
  .theme {
    display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 0;
    border: none; background: none; color: var(--text); font: inherit; text-align: left;
  }
  .theme img { width: 100%; height: auto; border-radius: 12px; margin-bottom: 7px; background: var(--surface); outline: 1px solid var(--line); }
  .theme.on img { outline: 3px solid var(--accent); outline-offset: 2px; }
  .theme b { font-size: 14px; font-weight: 600; }
  .theme .mark { color: var(--accent); margin-left: 6px; }
  .theme .like { font-size: 12px; color: var(--muted); line-height: 1.3; }
  .radios { display: flex; flex-direction: column; gap: 6px; }
  .radio { display: flex; gap: 10px; align-items: flex-start; padding: 8px 10px; border-radius: var(--r10, 10px); border: none; background: none; color: var(--muted); font: inherit; font-size: 13px; text-align: left; }
  .radio.on { background: color-mix(in srgb, var(--accent) 10%, transparent); color: var(--text); }
  .radio.off { opacity: 0.6; }
  .radio .dot { flex: none; width: 16px; height: 16px; border-radius: var(--r8, 8px); border: 1px solid var(--line); background: var(--surface2); margin-top: 1px; }
  .radio .dot.on { background: var(--accent); border: 4px solid var(--ring); }
  .radio .what { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  .radio .note { font-size: 12px; color: var(--faint); }
</style>
