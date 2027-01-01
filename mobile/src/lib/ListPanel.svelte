<script lang="ts">
  // A title's place on your lists: status, score, how far along; what each
  // list says, what hasn't got there, and taking it off them.
  import Button from "./Button.svelte";
  import Notes from "./Notes.svelte";
  import Select from "./Select.svelte";
  let { lists }: { lists: any } = $props();
</script>

<div class="box">
  <div class="row2">
    <Select options={lists.status.length ? [{ label: "Add to list", on: !lists.key, id: null }, ...lists.status] : []} />
    {#if lists.score}<Select options={lists.score} />{/if}
  </div>
  {#if lists.progress}
    <div class="progress">
      <Button b={lists.progress.minus} small />
      <b>{lists.progress.text}</b>
      <Button b={lists.progress.plus} small />
    </div>
  {/if}
  {#each lists.says as s}<p class="small" class:faint={!s.missing} class:missing={s.missing}>{s.text}</p>{/each}
  {#if lists.note}<p class="faint small">{lists.note}</p>{/if}
  {#if lists.warning}<p class="missing small">⚠ {lists.warning}</p>{/if}
  {#if lists.fixes.length}
    <div class="fixes">
      {#each lists.fixes as b}<Button {b} small />{/each}
    </div>
  {/if}
  <Notes notes={lists.notes} />
  <div class="foot">
    {#if lists.remove}<Button b={lists.remove} kind="link" small />{/if}
    <span class="grow"></span>
    <Button b={lists.refresh} kind="link" small />
  </div>
</div>

<style>
  .box { background: var(--surface); border: 1px solid var(--line); border-radius: var(--r12, 12px); padding: 12px 14px; display: flex; flex-direction: column; gap: 8px; }
  .box p { margin: 0; }
  .row2 { display: grid; grid-template-columns: 3fr 2fr; gap: 8px; }
  .progress { display: flex; align-items: center; gap: 10px; }
  .fixes { display: flex; flex-wrap: wrap; gap: 8px; }
  .foot { display: flex; align-items: center; margin: 0 -12px; }
  .grow { flex: 1; }
  .missing { color: var(--gold); }
</style>
