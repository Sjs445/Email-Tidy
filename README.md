# Email Tidy

A small app to tidy up your email inbox :mailbox_with_mail: by unsubscribing from mailing lists for you. It runs on your own device.

## How does it work?

Email Tidy reads the headers of the mail in your inbox and looks for the infamous `List-Unsubscribe` header. :link:

* **One-click unsubscribe.** When a sender supports it and the message passes DKIM, one tap sends the request. No web page, no second "are you sure?" click.
* **Move to spam.** For junk you don't trust, move all of a sender's inbox mail to spam without sending them anything.
* **History.** It remembers what you unsubscribed from and flags senders that are **still sending** more than 2 days later.

Senders with a verified one-click option are listed. If a sender redirects instead, you can open their page to confirm.

## The goal of Email Tidy :heavy_check_mark:

Email Tidy's mission is to keep unwanted mail out of your inbox, save you valuable time and help you take back control of your inbox. :boom:

## Completely Open Source

With a closed source email cleaner, you can't check what it does with your inbox. Email Tidy is fully open source, so you can see that it only does what it needs to in order to clean up your mail. There is no Email Tidy server, so your mail is never collected or sold.

![freedom](https://i.giphy.com/media/v1.Y2lkPTc5MGI3NjExejZjbXhic3piZ3NhY3ZxM211d3c0aGI1bmVvdHBsdHJ5NHZsbjl1aCZlcD12MV9pbnRlcm5hbF9naWZfYnlfaWQmY3Q9Zw/6901DbEbbm4o0/giphy.gif)

### What data is stored?

Everything stays on your device:

* Your login, in the system keychain (a password or app password, or a sign-in token for Gmail and Outlook)
* Your server settings, if you use an **Other** account, also in the keychain
* The addresses you've unsubscribed from and when, in a small history file for each account

Scan results are kept in memory only. Tap a sender to see recent subjects. Yahoo, iCloud, Outlook and Other scans download message headers, and Gmail scans request only the sender, subject, unsubscribe and authentication headers. Nothing from them is saved. Email Tidy **never** downloads or stores the body of an email.

### What does it connect to?

* Your email provider (and Google or Microsoft sign-in for Gmail and Outlook)
* A sender's unsubscribe address, only when you tap **Unsubscribe**. That sender can see your IP address.

Gmail's **Quick scan** asks Google to search your inbox for likely mailing list mail. It's much faster, but may miss some senders.

## Supported accounts

| Provider | Status |
| --- | --- |
| Yahoo | Working, with an app password |
| Gmail | Working, with Google sign-in (desktop only) |
| iCloud | Experimental and untested |
| Outlook / Microsoft 365 | Experimental, sign-in works but scanning is untested (desktop only) |
| Other IMAP servers | Experimental and untested, port 993 only |

For **Other** accounts, one-click needs the DKIM server name: what appears right after `Authentication-Results:` in a raw message. Without it you can open a sender's page or move their mail to spam.

Desktop development happens on Linux. iPhone support is in progress.

## Build it yourself :hammer_and_wrench:

You'll need [Rust](https://rustup.rs) and a current LTS of [Node.js](https://nodejs.org). On Ubuntu or Linux Mint:

```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev pkg-config
```

The sign-in values below are only needed at build time. Don't commit them.

For Gmail, create a Google Cloud project, enable the Gmail API, add the `gmail.modify` scope and create an OAuth client of type **Desktop app**. While the project is in Testing, add yourself as a test user and expect to sign in again every 7 days. Then set these before building (skip them if you don't need Gmail):

```sh
export GOOGLE_CLIENT_ID="your-client-id"
export GOOGLE_CLIENT_SECRET="your-client-secret"
```

For Outlook, register an app in the [Microsoft Entra admin center](https://entra.microsoft.com) for organizational and personal Microsoft accounts. Add the **Mobile and desktop** redirect `http://localhost` and the delegated `IMAP.AccessAsUser.All`, `offline_access`, `openid` and `email` permissions. No secret is needed:

```sh
export MICROSOFT_CLIENT_ID="your-application-client-id"
```

Run it:

```sh
cd app
npm ci
npm run tauri dev
```

Run the tests:

```sh
cargo test --manifest-path crates/core/Cargo.toml
```

## Technologies Used :dependabot:

* **Rust** :crab: for the mail scanning, unsubscribing and history (`crates/core`)
* **Tauri** for the desktop and mobile app (`app/src-tauri`)
* **Svelte** for the interface (`app/src`)
* A small command line scanner for Yahoo (`crates/cli`)

The original web version (FastAPI, React, PostgreSQL) is tagged `v1-web`. Its code in `backend`, `frontend` and `k8s` is no longer maintained.

## License

[Mozilla Public License 2.0](LICENSE)
