<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  // Bare startup check. The real interface waits for approval of DESIGN.md.
  type Status = { schema: number; sqlite: string; accounts: number };
  const status = invoke<Status>("app_status");
</script>

<main>
  <h1>Talaria</h1>
  {#await status}
    <p>Opening the local database…</p>
  {:then s}
    <p>Database ready: schema {s.schema}, SQLite {s.sqlite}, {s.accounts} accounts.</p>
  {:catch e}
    <p role="alert">Could not open the local database: {e}</p>
  {/await}
</main>
