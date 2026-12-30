<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  type Row = { address: string; from: string; result?: string };

  let email = $state("");
  let password = $state("");
  let rows = $state<Row[]>([]);
  let status = $state("");

  async function scan() {
    status = "Scanning…";
    try {
      rows = await invoke<Row[]>("scan", { email, password });
      status = `${rows.length} senders with one-click`;
    } catch (e) {
      status = String(e);
    }
  }

  async function unsubscribe(row: Row) {
    row.result = "Sending…";
    try {
      const code = await invoke<number>("unsubscribe", { address: row.address });
      row.result = `Requested (${code})`;
    } catch (e) {
      row.result = String(e);
    }
  }
</script>

<main>
  <input bind:value={email} type="email" placeholder="Yahoo email" autocapitalize="off" />
  <input bind:value={password} type="password" placeholder="App password" />
  <button onclick={scan}>Scan</button>
  <p>{status}</p>

  {#each rows as row (row.address)}
    <p>
      {row.from}<br />
      <button onclick={() => unsubscribe(row)} disabled={!!row.result}>
        {row.result ?? "Unsubscribe"}
      </button>
    </p>
  {/each}
</main>

<style>
  main {
    font-family: system-ui;
    padding: env(safe-area-inset-top) 1rem 1rem;
  }
  input {
    display: block;
    width: 100%;
    margin-bottom: 0.5rem;
    font-size: 16px;
  }
</style>
