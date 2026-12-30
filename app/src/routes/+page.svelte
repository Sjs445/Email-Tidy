<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";

  type Row = {
    address: string;
    from: string;
    status: "new" | "unsubscribed" | "still-sending";
    result?: string;
  };

  let email = $state("");
  let password = $state("");
  let rows = $state<Row[]>([]);
  let status = $state("");
  let saved = $state("");

  onMount(async () => {
    try {
      saved = (await invoke<string | null>("saved_email")) ?? "";
      email = saved;
    } catch (e) {
      status = String(e);
    }
  });

  async function forget() {
    try {
      await invoke("forget_login");
      saved = "";
      status = "Saved password removed";
    } catch (e) {
      status = String(e);
    }
  }

  async function scan() {
    status = "Scanning…";
    try {
      rows = await invoke<Row[]>("scan", { email, password });
      status = `${rows.length} senders with one-click`;
      saved = email;
      password = "";
    } catch (e) {
      status = String(e);
    }
  }

  async function unsubscribe(row: Row) {
    row.result = "Sending…";
    try {
      const code = await invoke<number>("unsubscribe", { address: row.address });
      row.result =
        code >= 200 && code < 300 ? `Requested (${code})` : `Not accepted (${code})`;
    } catch (e) {
      row.result = String(e);
    }
  }
</script>

<main>
  <input bind:value={email} type="email" placeholder="Yahoo email" autocapitalize="off" />
  <input
    bind:value={password}
    type="password"
    placeholder={saved && saved === email ? "Password saved" : "App password"}
  />
  <button onclick={scan}>Scan</button>
  {#if saved}
    <button onclick={forget}>Forget password</button>
  {/if}
  <p>{status}</p>

  {#each rows as row (row.address)}
    <p>
      {row.from}<br />
      {#if row.status === "still-sending"}
        <strong>Still sending</strong><br />
      {/if}
      <button
        onclick={() => unsubscribe(row)}
        disabled={!!row.result || row.status === "unsubscribed"}
      >
        {row.result ?? (row.status === "unsubscribed" ? "Unsubscribed" : "Unsubscribe")}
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
