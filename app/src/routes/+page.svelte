<script lang="ts">
  import "@fontsource-variable/instrument-sans";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";

  type Row = {
    address: string;
    from: string;
    status: "new" | "unsubscribed" | "still-sending";
    count: number;
    last: number;
    result?: string;
    note?: string;
    confirming?: boolean;
    moving?: boolean;
  };

  let email = $state("");
  let password = $state("");
  let rows = $state<Row[]>([]);
  let status = $state("");
  let saved = $state("");
  let scanning = $state(false);
  let failed = $state(false);
  let limit = $state(500);
  let sort = $state<"count" | "newest" | "name">("count");
  let progress = $state("");

  const needsPassword = $derived(!saved || saved !== email || failed);
  const sorted = $derived(
    [...rows].sort((a, b) =>
      sort === "name"
        ? name(a).localeCompare(name(b))
        : sort === "newest"
          ? b.last - a.last
          : b.count - a.count,
    ),
  );

  onMount(() => {
    const unlisten = listen<[number, number]>("scan-progress", ({ payload: [done, total] }) => {
      progress = `${done.toLocaleString()} of ${total.toLocaleString()} emails`;
    });
    loadSaved();
    return () => {
      unlisten.then((stop) => stop());
    };
  });

  async function loadSaved() {
    try {
      saved = (await invoke<string | null>("saved_email")) ?? "";
      email = saved;
    } catch (e) {
      status = String(e);
    }
  }

  // Decodes headers such as =?UTF-8?B?...?=
  function decode(text: string) {
    return text
      .replace(/\?=\s+=\?/g, "?==?")
      .replace(/=\?([^?]+)\?([bq])\?([^?]*)\?=/gi, (match, charset, kind, data) => {
        try {
          const binary =
            kind.toLowerCase() === "b"
              ? atob(data)
              : data
                  .replace(/_/g, " ")
                  .replace(/=([0-9a-f]{2})/gi, (_: string, hex: string) =>
                    String.fromCharCode(parseInt(hex, 16)),
                  );
          const bytes = Uint8Array.from(binary, (c) => c.charCodeAt(0));
          return new TextDecoder(charset).decode(bytes);
        } catch {
          return match;
        }
      });
  }

  function name(row: Row) {
    const display = decode(row.from.split("<")[0]).replace(/"/g, "").trim();
    return display || row.address;
  }

  async function scan(event: SubmitEvent) {
    event.preventDefault();
    scanning = true;
    status = "";
    progress = "Signing in";
    try {
      rows = await invoke<Row[]>("scan", { email, password, limit });
      failed = false;
      status = rows.length
        ? `${rows.length} senders you can unsubscribe from`
        : "No one-click senders found";
      saved = email;
      password = "";
    } catch (e) {
      status = String(e);
      failed = true;
    } finally {
      scanning = false;
    }
  }

  async function forget() {
    try {
      await invoke("forget_login");
      saved = "";
      rows = [];
      email = "";
      status = "Signed out";
    } catch (e) {
      status = String(e);
    }
  }

  async function unsubscribe(row: Row) {
    row.result = "Sending";
    row.note = undefined;
    try {
      const code = await invoke<number>("unsubscribe", { address: row.address });
      row.result = code >= 200 && code < 300 ? "Requested" : `Not accepted (${code})`;
    } catch (e) {
      row.result = undefined;
      row.note = String(e);
    }
  }

  async function reportSpam(row: Row) {
    // first click asks, second click moves
    if (!row.confirming) {
      row.confirming = true;
      return;
    }
    row.confirming = false;
    row.moving = true;
    try {
      const moved = await invoke<number>("report_spam", { address: row.address });
      rows = rows.filter((r) => r.address !== row.address);
      status = `Moved ${moved} ${moved === 1 ? "email" : "emails"} from ${row.address} to spam`;
    } catch (e) {
      row.moving = false;
      row.note = String(e);
    }
  }
</script>

<main>
  <h1>Email Tidy</h1>

  <form onsubmit={scan}>
    <input
      bind:value={email}
      type="email"
      aria-label="Yahoo email"
      placeholder="Yahoo email"
      autocapitalize="off"
      required
    />
    {#if needsPassword}
      <input
        bind:value={password}
        type="password"
        aria-label="App password"
        placeholder="App password"
      />
    {/if}
    <label class="option">
      Emails to scan
      <select bind:value={limit} disabled={scanning}>
        <option value={500}>Latest 500</option>
        <option value={2000}>Latest 2,000</option>
        <option value={5000}>Latest 5,000</option>
        <option value={4294967295}>Whole inbox</option>
      </select>
    </label>
    <button class="primary" disabled={scanning}>{scanning ? "Scanning" : "Scan inbox"}</button>
  </form>

  <p class="status" role="status">
    {#if scanning}
      <span class="spinner" aria-hidden="true"></span>{progress}
    {:else}
      {status}
    {/if}
  </p>

  {#if rows.length}
    <label class="option">
      Sort by
      <select bind:value={sort}>
        <option value="count">Most emails</option>
        <option value="newest">Newest</option>
        <option value="name">Name</option>
      </select>
    </label>
  {/if}

  <ul>
    {#each sorted as row (row.address)}
      <li>
        <div class="who">
          <span class="name">{name(row)}</span>
          <span class="address">{row.address}</span>
          <span class="address">{row.count} {row.count === 1 ? "email" : "emails"}</span>
          {#if row.status === "still-sending"}
            <span class="warning">Still sending</span>
          {/if}
          {#if row.note}
            <span class="warning">{row.note}</span>
          {/if}
        </div>
        <div class="actions">
        <button
          class="spam"
          aria-label="Move all mail from this sender to spam"
          onclick={() => reportSpam(row)}
          onblur={() => (row.confirming = false)}
          disabled={row.moving}
        >
          {#if row.moving}
            <span class="spinner" aria-hidden="true"></span>
          {:else if row.confirming}
            Move to spam?
          {:else}
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
              <path d="M8 3h8l5 5v8l-5 5H8l-5-5V8z" />
              <path d="M12 8v5M12 16.5v.01" />
            </svg>
          {/if}
          <span class="tip" aria-hidden="true">Move all their mail to spam. Sends them nothing.</span>
        </button>
        <button
          onclick={() => unsubscribe(row)}
          disabled={!!row.result || row.status === "unsubscribed"}
        >
          {row.result ?? (row.status === "unsubscribed" ? "Unsubscribed" : "Unsubscribe")}
        </button>
        </div>
      </li>
    {/each}
  </ul>

  {#if saved}
    <button class="link" onclick={forget}>Sign out</button>
  {/if}
</main>

<style>
  :global(html) {
    background: #000;
    color: #f2f2f2;
    color-scheme: dark;
    font-family: "Instrument Sans Variable", sans-serif;
  }
  :global(body) {
    margin: 0;
  }
  main {
    max-width: 34rem;
    margin: 0 auto;
    padding: calc(env(safe-area-inset-top) + 2.5rem) 1.25rem 3rem;
  }
  h1 {
    margin: 0 0 2rem;
    font-size: 2.25rem;
    font-weight: 500;
    letter-spacing: -0.035em;
  }
  input,
  button {
    font: inherit;
    color: inherit;
    background: none;
  }
  input {
    box-sizing: border-box;
    width: 100%;
    padding: 0.85rem 0;
    border: 0;
    border-bottom: 1px solid #2a2a2a;
    border-radius: 0;
    outline: none;
    font-size: 1rem;
  }
  input:focus {
    border-bottom-color: #f2f2f2;
  }
  button {
    flex: none;
    padding: 0.45rem 0.9rem;
    border: 1px solid #3a3a3a;
    border-radius: 999px;
    font-size: 0.875rem;
    cursor: pointer;
  }
  button:hover:enabled {
    border-color: #f2f2f2;
  }
  button:focus-visible {
    outline: 2px solid #f2f2f2;
    outline-offset: 2px;
  }
  button:disabled {
    border-color: transparent;
    color: #777;
    cursor: default;
  }
  .primary {
    width: 100%;
    margin-top: 1.5rem;
    padding: 0.8rem;
    background: #f2f2f2;
    color: #000;
    font-size: 1rem;
    font-weight: 600;
  }
  .primary:disabled {
    background: #222;
  }
  .link {
    margin-top: 0.75rem;
    padding: 0;
    border: 0;
    color: #8a8a8a;
    text-decoration: underline;
  }
  .option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0.75rem 0;
    color: #8a8a8a;
  }
  select {
    border: 0;
    background: #000;
    color: #f2f2f2;
    font: inherit;
  }
  .spinner {
    display: inline-block;
    width: 0.9em;
    height: 0.9em;
    margin-right: 0.6em;
    vertical-align: -0.1em;
    border: 2px solid #333;
    border-top-color: #f2f2f2;
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .actions {
    display: flex;
    flex: none;
    gap: 0.5rem;
  }
  .spam {
    position: relative;
    display: inline-flex;
    align-items: center;
  }
  .spam .spinner {
    margin: 0;
  }
  .tip {
    position: absolute;
    right: 0;
    bottom: calc(100% + 0.5rem);
    z-index: 1;
    width: 12rem;
    padding: 0.5rem 0.7rem;
    border: 1px solid #3a3a3a;
    border-radius: 0.5rem;
    background: #000;
    color: #f2f2f2;
    font-size: 0.8rem;
    text-align: left;
    visibility: hidden;
    pointer-events: none;
  }
  .spam:hover .tip,
  .spam:focus-visible .tip {
    visibility: visible;
  }
  .status {
    min-height: 1.5em;
    margin: 2rem 0 0.5rem;
    color: #8a8a8a;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 1rem 0;
    border-top: 1px solid #1c1c1c;
  }
  .who {
    display: grid;
    min-width: 0;
  }
  .name,
  .address {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    font-size: 1.05rem;
    font-weight: 500;
  }
  .address {
    color: #8a8a8a;
    font-size: 0.85rem;
  }
  .warning {
    color: #ffb454;
    font-size: 0.85rem;
  }
</style>
