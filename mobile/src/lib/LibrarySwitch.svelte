<script lang="ts">
  // The library's two faces: its list, and its kind's calendar. A library
  // page passes `to_calendar` (none: its kind has no calendar, and there's
  // no switch); the calendar passes `to_library`.
  import { press } from "./api";

  let { to_calendar = null, to_library = null }: { to_calendar?: string | null; to_library?: string | null } =
    $props();
</script>

{#if to_calendar != null || to_library != null}
  <div class="switch">
    <button class:on={to_library == null} onclick={() => to_library != null && press(to_library)}>Library</button>
    <button class:on={to_calendar == null} onclick={() => to_calendar != null && press(to_calendar)}>Calendar</button>
  </div>
{/if}

<style>
  .switch { display: flex; gap: 4px; padding: 4px; margin-bottom: 12px; border-radius: var(--r12, 12px); background: var(--surface); }
  .switch button { flex: 1; padding: 8px; border: none; border-radius: var(--r9, 9px); background: none; color: var(--muted); font: inherit; font-weight: 600; }
  .switch button.on { background: color-mix(in srgb, var(--accent) 22%, transparent); color: var(--text); }
</style>
