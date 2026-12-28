<script lang="ts" module>
  import type { IconName } from "./Icon.svelte";
  export const folderIcon = (key: string) => (({ inbox: "inbox", starred: "star", drafts: "pen", sent: "sent", archive: "archive", trash: "trash", junk: "junk" }) as Record<string, IconName>)[key] ?? "folder";
</script>

<script lang="ts">
  import type { Box } from "./api";
  import Icon from "./Icon.svelte";

  type Props = { mode: "names" | "icons"; main: Box[]; more: Box[]; key: string; show: (key: string) => void };
  let { mode, main, more, key, show }: Props = $props();
</script>

{#if mode === "names"}
  <nav class="names" aria-label="Folders">
    {#each [...main, ...more] as b (b.key)}
      <button type="button" aria-current={b.key === key} onclick={() => show(b.key)}><Icon name={folderIcon(b.key)} /><span>{b.name}</span>{#if b.count}<span class="n">{b.count}</span>{/if}</button>
    {/each}
  </nav>
{:else}
  <nav class="strip" aria-label="Folders">
    {#each main as b (b.key)}
      <button type="button" title={b.name} aria-label="{b.name}{b.count ? `, ${b.count}` : ''}" aria-current={b.key === key} onclick={() => show(b.key)}><Icon name={folderIcon(b.key)} />{#if b.count}<span class="n">{b.count > 99 ? "99+" : b.count}</span>{/if}</button>
    {/each}
    {#if more.length}<button type="button" class="others" title="More folders" aria-label="More folders" aria-current={more.some((b) => b.key === key)} popovertarget="folders"><Icon name="folder" /></button>{/if}
  </nav>
{/if}

<style>
  .strip { display: flex; flex-direction: column; gap: 0.25rem; width: 3.3rem; padding: 4px; overflow-y: auto; scrollbar-width: none; }
  .strip button { position: relative; display: grid; place-items: center; width: 2.7rem; height: 2.6rem; border: 0; border-radius: var(--r); background: none; color: var(--dim); flex: none; }
  .strip button:hover { background: var(--hover); color: var(--ink); }
  .strip button[aria-current="true"] { background: var(--bg); color: var(--accent); }
  .strip .n { position: absolute; top: -0.15rem; right: -0.15rem; min-width: 1.15rem; padding: 0 0.2rem; border-radius: 7px; font-size: 0.87rem; line-height: 1.15rem; text-align: center; background: var(--ink); color: var(--bg); }
  .others { anchor-name: --more; }
</style>
