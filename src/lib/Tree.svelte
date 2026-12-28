<script lang="ts">
  import { size, type Folder } from "./format";
  import Icon from "./Icon.svelte";
  import Tree from "./Tree.svelte";

  let { folder, open, top = false }: { folder: Folder; open: (index: number, name: string) => void; top?: boolean } = $props();
  // Folders are built when they are unfolded; an archive can have thousands.
  let unfolded = $state<Record<string, boolean>>({});
</script>

<ul class={[top && "top"]}>
  {#each folder.folders as f (f.name)}
    <li><details ontoggle={(e) => (unfolded[f.name] = e.currentTarget.open)}>
      <summary><Icon name="folder" /><span>{f.name}</span></summary>
      {#if unfolded[f.name]}<Tree folder={f} {open} />{/if}
    </details></li>
  {/each}
  {#each folder.files as f (f.index)}
    <li><button type="button" onclick={() => open(f.index, f.name)}><Icon name="file" /><span>{f.name}</span><small>{size(f.size)}</small></button></li>
  {/each}
</ul>

<style>
  ul { padding-left: 1.6rem; }
  .top { padding: 0.6rem; }
  summary, button { display: flex; align-items: center; gap: 0.7rem; width: 100%; min-height: 2.2rem; padding: 0.2rem 0.6rem; border: 0; border-radius: var(--r); background: none; text-align: left; cursor: pointer; }
  summary:hover, button:hover { background: var(--hover); }
  summary { list-style: none; font-weight: 550; }
  summary::before { content: ""; width: 0.45rem; height: 0.45rem; margin: 0 0.1rem; border: solid currentColor; border-width: 0 1.6px 1.6px 0; transform: rotate(-45deg); flex: none; }
  details[open] > summary::before { transform: rotate(45deg); }
  li > button { padding-left: 1.95rem; }
  span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  small { margin-left: auto; color: var(--dim); font-size: 0.93rem; white-space: nowrap; }
</style>
