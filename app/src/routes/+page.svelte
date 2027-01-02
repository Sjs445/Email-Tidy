<script lang="ts">
  import "@fontsource-variable/instrument-sans";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { authenticate } from "tauri-plugin-web-auth-api";
  import { onMount } from "svelte";
  import { slide } from "svelte/transition";

  type Row = {
    address: string;
    from: string;
    status: "new" | "unsubscribed" | "still-sending";
    count: number;
    last: number;
    one_click: boolean;
    subjects: { date: number; text: string }[];
    open?: boolean;
    needsPage?: boolean;
    result?: string;
    note?: string;
    confirming?: boolean;
    moving?: boolean;
    offerDelete?: boolean;
    deleting?: boolean;
    deleted?: number;
    confirmingDelete?: boolean;
  };

  let email = $state("");
  let password = $state("");
  let rows = $state<Row[]>([]);
  let status = $state("");
  type Provider = {
    id: string;
    name: string;
    password_url: string;
    password_step: string;
    saved: string | null;
  };
  let providers = $state<Provider[]>([]);
  let current = $state<Provider>();
  function extra(id: string, name: string): Provider {
    return { id, name, password_url: "", password_step: "", saved: null };
  }
  let gmail = $state(extra("gmail", "Gmail"));
  let outlook = $state(extra("outlook", "Outlook"));
  let other = $state(extra("other", "Other"));
  let server = $state("");
  let dkimServer = $state("");
  let loadError = $state("");
  let signingIn = $state(false);
  let quick = $state(true);
  const isGmail = $derived(current?.id === "gmail");
  const isOauth = $derived(isGmail || current?.id === "outlook");
  const isOther = $derived(current?.id === "other");

  // iPhone uses Apple's sign-in sheet; desktop uses the browser
  async function signInOnIphone() {
    const start = await invoke<{ url: string; scheme: string }>("ios_sign_in_start");
    const { callbackUrl } = await authenticate({ url: start.url, callbackScheme: start.scheme });
    return invoke<string>("ios_sign_in_finish", { callbackUrl });
  }

  async function signIn() {
    signingIn = true;
    const onIphone = /iPhone|iPad/.test(navigator.userAgent);
    status = onIphone ? "Signing in" : "Finish signing in in your browser";
    try {
      email =
        onIphone && isGmail
          ? await signInOnIphone()
          : await invoke<string>("oauth_sign_in", { provider: current!.id });
      current!.saved = email;
      failed = false;
      status = "";
    } catch (e) {
      status = String(e);
    } finally {
      signingIn = false;
    }
  }
  const saved = $derived(current?.saved ?? "");

  function open(provider: Provider) {
    if (current?.id !== provider.id) {
      rows = [];
      status = "";
      password = "";
      failed = false;
      email = provider.saved ?? "";
    }
    current = provider;
    view = "account";
  }
  let scanning = $state(false);
  let failed = $state(false);
  let limit = $state(500);
  let sort = $state<"count" | "newest" | "name">("count");
  let progress = $state("");
  let view = $state<"home" | "accounts" | "account">("home");

  async function openSource() {
    try {
      await openUrl("https://github.com/Sjs445/Email-Tidy");
    } catch (e) {
      status = String(e);
    }
  }

  async function openPasswordPage() {
    try {
      await openUrl(current!.password_url);
    } catch (e) {
      status = String(e);
    }
  }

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
      providers = await invoke<Provider[]>("providers");
      for (const account of [gmail, outlook, other]) {
        account.saved = await invoke<string | null>("saved_email", { provider: account.id });
      }
    } catch (e) {
      loadError = String(e);
    }
  }

  let swipeStart: { x: number; y: number } | undefined;
  let dragX = $state(0);
  let dragging = $state(false);
  // animates the release, both snapping back and sliding off
  let settling = $state(false);

  function touchStart(event: TouchEvent) {
    const { clientX: x, clientY: y } = event.touches[0];
    // only from the left edge, like other iPhone apps
    const fromEdge = event.touches.length === 1 && x < 48;
    swipeStart = fromEdge && view !== "home" && !scanning && !signingIn ? { x, y } : undefined;
  }

  function touchMove(event: TouchEvent) {
    if (!swipeStart) return;
    const across = event.touches[0].clientX - swipeStart.x;
    const down = Math.abs(event.touches[0].clientY - swipeStart.y);
    // a mostly vertical drag is a scroll, not a swipe
    if (!dragging && down > Math.max(across, 10)) {
      swipeStart = undefined;
      return;
    }
    if (!dragging && across < 10) return;
    dragging = true;
    dragX = Math.max(0, across);
  }

  function touchEnd() {
    if (!swipeStart) return;
    swipeStart = undefined;
    dragging = false;
    settling = true;
    if (dragX < 90) {
      dragX = 0; // snaps back
      setTimeout(() => (settling = false), 200);
      return;
    }
    const target = view === "account" ? "accounts" : "home";
    dragX = window.innerWidth; // slides the rest of the way off
    setTimeout(() => {
      settling = false; // so the next screen doesn't glide back from the right
      view = target;
      dragX = 0;
    }, 200);
  }

  function touchCancel() {
    swipeStart = undefined;
    dragging = false;
    dragX = 0;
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
      rows = await invoke<Row[]>("scan", { provider: current!.id, email, password: password.replace(/\s/g, ""), limit, quick, server, dkimServer });
      failed = false;
      status = rows.length
        ? `${rows.length} senders you can unsubscribe from`
        : "No one-click senders found";
      current!.saved = email;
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
      await invoke("forget_login", { provider: current!.id });
      current!.saved = null;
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
      if (code >= 300 && code < 400) {
        row.result = undefined;
        row.needsPage = true;
        row.note = "This sender wants you to confirm on their page.";
      }
      row.offerDelete = code >= 200 && code < 300;
    } catch (e) {
      row.result = undefined;
      row.note = String(e);
    }
  }

  async function openPage(row: Row) {
    try {
      await invoke("open_page", { address: row.address });
      row.offerDelete = true;
    } catch (e) {
      row.note = String(e);
    }
  }

  // iPhone doesn't focus tapped buttons, so blur can't be relied on to cancel
  function cancelConfirms(event: PointerEvent) {
    if ((event.target as Element).closest("button.confirming")) return;
    for (const row of rows) {
      row.confirming = false;
      row.confirmingDelete = false;
    }
  }

  function trash(row: Row) {
    // first tap asks, second tap moves
    if (!row.confirmingDelete) {
      row.confirmingDelete = true;
      return;
    }
    row.confirmingDelete = false;
    deleteMail(row);
  }

  const slideTime = window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 220;

  function day(seconds: number) {
    return new Date(seconds * 1000).toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
    });
  }

  // only ever runs from a Delete or trash button
  async function deleteMail(row: Row) {
    row.deleting = true;
    row.note = undefined;
    try {
      row.deleted = await invoke<number>("delete_mail", { address: row.address });
      row.offerDelete = false;
    } catch (e) {
      row.note = String(e);
    } finally {
      row.deleting = false;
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

<svelte:window
  onpointerdown={cancelConfirms}
  ontouchstart={touchStart}
  ontouchmove={touchMove}
  ontouchend={touchEnd}
  ontouchcancel={touchCancel}
/>

<main
  class:settling
  style:transform={dragX ? `translateX(${dragX}px)` : undefined}
>
  {#if view !== "home"}
    <h1>Email Tidy</h1>
  {/if}

  {#if view === "home"}
    <section class="view home">
      <h1>Email<br />Tidy</h1>
      <p class="lead">Take back control of your inbox.</p>
      <p class="promise">
        Free and open source. It runs on your device, with no server of ours in between, so your
        mail is never collected or sold.
      </p>
      <button class="primary" onclick={() => (view = "accounts")}>Get started</button>
      <button class="link" onclick={openSource}>Read the source</button>
    </section>
  {:else if view === "accounts"}
  <div class="view from-left">
    <button class="link back" onclick={() => (view = "home")}>Back</button>
    {#each providers as provider (provider.id)}
      <button class="account" onclick={() => open(provider)}>
        {provider.name}
        <span>{provider.saved ?? "Not signed in"}</span>
      </button>
    {/each}
    {#each [gmail, outlook, other] as account (account.id)}
      <button class="account" onclick={() => open(account)}>
        {account.name}
        <span>{account.saved ?? "Not signed in"}</span>
      </button>
    {/each}
    <p class="status">{loadError}</p>
  </div>
  {:else}
  <div class="view from-right">
  <button class="link back" onclick={() => (view = "accounts")} disabled={scanning || signingIn}>
    Switch account
  </button>

  <form onsubmit={scan}>
    {#if isOauth}
      {#if !saved || failed}
        <button type="button" class="primary" onclick={signIn} disabled={signingIn}>
          Sign in with {isGmail ? "Google" : "Microsoft"}
        </button>
      {/if}
    {:else}
    {#if isOther && (!saved || failed)}
      <input bind:value={server} aria-label="IMAP server" placeholder="IMAP server, e.g. imap.example.com" autocapitalize="off" required />
      <input bind:value={dkimServer} aria-label="DKIM server name (optional)" placeholder="DKIM server name (optional)" autocapitalize="off" />
      <p class="help">e.g. mail.example.com, found after "Authentication-Results:" in a raw message. Adding it enables one-click.</p>
    {/if}
    <input
      bind:value={email}
      type="email"
      aria-label="Email address"
      placeholder="Email address"
      autocapitalize="off"
      required
    />
    {#if needsPassword}
      <div class="help" hidden={isOther}>
        <p>{current?.name} needs an app password, which is separate from your normal one.</p>
        <button type="button" onclick={openPasswordPage}>Create app password</button>
        <ol>
          <li>Sign in to {current?.name}.</li>
          <li>{current?.password_step}</li>
          <li>Name it Email Tidy, then copy the password and paste it here.</li>
        </ol>
      </div>
      <input
        bind:value={password}
        type="password"
        aria-label={isOther ? "Password" : "App password"}
        placeholder={isOther ? "Password" : "App password"}
      />
    {/if}
    {/if}
    {#if isGmail}
      <label class="option">
        Quick scan (may miss some senders)
        <input class="check" type="checkbox" bind:checked={quick} disabled={scanning} />
      </label>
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
    <button class="primary" disabled={scanning || (isOauth && !saved)}>{scanning ? "Scanning" : "Scan inbox"}</button>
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
      <li class:open={row.open}>
        <button class="who" aria-expanded={!!row.open} onclick={() => (row.open = !row.open)}>
          <span class="name">{name(row)}</span>
          <span class="address">{row.address}</span>
          <span class="address">{row.count} {row.count === 1 ? "email" : "emails"}</span>
          {#if row.status === "still-sending"}
            <span class="warning">Still sending</span>
          {/if}
          {#if row.note}
            <span class="warning">{row.note}</span>
          {/if}
          {#if row.deleted !== undefined}
            <span class="address">Moved {row.deleted} to Trash</span>
          {/if}
        </button>
        <div class="actions">
        <button
          class="spam"
          aria-label="Move all mail from this sender to spam"
          onclick={() => reportSpam(row)}
          class:confirming={row.confirming}
          disabled={row.moving}
        >
          {#if row.moving}
            <span class="spinner" aria-hidden="true"></span>
          {:else if row.confirming}
            Move to spam?
          {:else}
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M12 3c.8 4 6 5.8 6 11.5a6 6 0 0 1-12 0c0-2.6 1.1-4.4 2.6-5.9.2 1.7 1 2.7 2.2 3.1C10.3 8.8 10.4 5.6 12 3z" />
            </svg>
          {/if}
          <span class="tip" aria-hidden="true">Move all their mail to spam. Sends them nothing.</span>
        </button>
        <button
          class="spam"
          aria-label="Move all mail from this sender to Trash"
          onclick={() => trash(row)}
          class:confirming={row.confirmingDelete}
          disabled={row.deleting || row.moving}
        >
          {#if row.deleting}
            <span class="spinner" aria-hidden="true"></span>
          {:else if row.confirmingDelete}
            Move to Trash?
          {:else}
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M4 7h16M10 3h4M6 7l1 13h10l1-13M10 11v5M14 11v5" />
            </svg>
          {/if}
          <span class="tip" aria-hidden="true">Move all their mail to Trash. You can recover it.</span>
        </button>
        <button
          onclick={() => (row.one_click && !row.needsPage ? unsubscribe(row) : openPage(row))}
          disabled={!!row.result || row.status === "unsubscribed"}
        >
          {row.result ??
            (row.status === "unsubscribed"
              ? "Unsubscribed"
              : row.one_click && !row.needsPage
                ? "Unsubscribe"
                : "Open page")}
        </button>
        </div>
        {#if row.open}
          <div class="details" transition:slide={{ duration: slideTime }}>
            <p class="full">{row.address}</p>
            {#each row.subjects as subject}
              <p class="subject">
                <span>{decode(subject.text)}</span>
                <time>{day(subject.date)}</time>
              </p>
            {/each}
          </div>
        {/if}
        {#if row.offerDelete}
          <div class="offer">
            <span>Delete all inbox mail from this address, including any receipts?</span>
            <button onclick={() => deleteMail(row)} disabled={row.deleting}>
              {row.deleting ? "Deleting" : "Delete"}
            </button>
            <button onclick={() => (row.offerDelete = false)} disabled={row.deleting}>Keep</button>
          </div>
        {/if}
      </li>
    {/each}
  </ul>

  {#if saved}
    <button class="link" onclick={forget}>Sign out</button>
  {/if}
  </div>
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
    overflow-x: clip;
    max-width: 34rem;
    margin: 0 auto;
    padding: calc(env(safe-area-inset-top) + 2.5rem) 1.25rem 3rem;
    -webkit-user-select: none;
    user-select: none;
    -webkit-touch-callout: none;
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
  .primary:active:enabled {
    background: #a8a8a8;
    transform: scale(0.97);
    transition: none;
  }
  button {
    -webkit-tap-highlight-color: transparent;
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
  input.check {
    width: 1.1rem;
    height: 1.1rem;
    padding: 0;
    accent-color: #f2f2f2;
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
  :global(body) {
    overflow-x: hidden;
  }
  main.settling {
    transition: transform 200ms ease-out;
  }
  .view {
    animation: enter 260ms cubic-bezier(0.22, 1, 0.36, 1);
  }
  .from-left {
    --from: -1.5rem;
  }
  .from-right {
    --from: 1.5rem;
  }
  .help,
  ul > li {
    animation: appear 220ms ease-out;
  }
  @keyframes enter {
    from {
      opacity: 0;
      transform: translateX(var(--from));
    }
  }
  @keyframes appear {
    from {
      opacity: 0;
    }
  }
  button {
    transition:
      border-color 150ms,
      background-color 150ms,
      color 150ms;
  }
  @media (prefers-reduced-motion: reduce) {
    .view,
    .help,
    ul > li {
      animation: none;
    }
  }
  .home {
    --from: -1.5rem;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    min-height: 75vh;
  }
  .home h1 {
    margin: 0;
    font-size: clamp(4rem, 20vw, 7rem);
    line-height: 0.9;
  }
  .lead {
    margin: 2rem 0 0.75rem;
    font-size: 1.35rem;
  }
  .promise {
    max-width: 24rem;
    margin: 0 0 1rem;
    color: #8a8a8a;
    line-height: 1.6;
  }
  .account {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    padding: 1.25rem 0;
    border: 0;
    border-bottom: 1px solid #1c1c1c;
    border-radius: 0;
    font-size: 1.25rem;
  }
  .account span {
    color: #8a8a8a;
    font-size: 0.85rem;
  }
  .account:disabled {
    border-color: #1c1c1c;
  }
  .back {
    margin: 0 0 1rem;
  }
  .help {
    padding: 1rem 0;
    color: #8a8a8a;
    font-size: 0.9rem;
  }
  .help button {
    color: #f2f2f2;
  }
  .help ol {
    padding-left: 1.2rem;
    line-height: 1.6;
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
  .offer {
    display: flex;
    flex-basis: 100%;
    align-items: center;
    gap: 0.5rem;
    color: #8a8a8a;
    font-size: 0.85rem;
    animation: appear 220ms ease-out;
  }
  .offer span {
    flex: 1;
  }
  ul > li {
    flex-wrap: wrap;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 1rem 0;
    border-top: 1px solid #1c1c1c;
  }
  button.who {
    display: grid;
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    border-radius: 0;
    text-align: left;
    font-size: 1rem;
    -webkit-tap-highlight-color: transparent;
  }
  /* grey only while the row is held down */
  ul > li:has(> .who:active) {
    background: #161616;
  }
  .details {
    flex-basis: 100%;
    min-width: 0;
    font-size: 0.85rem;
  }
  .full {
    margin: 0 0 0.5rem;
    overflow-wrap: anywhere;
  }
  .subject {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    margin: 0;
    padding: 0.35rem 0;
    color: #8a8a8a;
    overflow-wrap: anywhere;
  }
  .subject time {
    flex: none;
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
