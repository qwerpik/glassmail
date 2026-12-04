<div align="center">

<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/banner.png"><img src="assets/readme/light/banner.png" alt="Origami" width="100%"></picture>

<p>
<a href="https://github.com/qwerpik/origami/releases/latest"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/btn-download.png"><img src="assets/readme/light/btn-download.png" alt="Download Origami" height="48"></picture></a>
<a href="CHANGELOG.md"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/btn-changelog.png"><img src="assets/readme/light/btn-changelog.png" alt="What's new" height="48"></picture></a>
<a href="PRIVACY.md"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/btn-privacy.png"><img src="assets/readme/light/btn-privacy.png" alt="Privacy" height="48"></picture></a>
<a href="#download"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/btn-play.png"><img src="assets/readme/light/btn-play.png" alt="Google Play soon" height="48"></picture></a>
</p>

<p>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/badge-noads.png"><img src="assets/readme/light/badge-noads.png" alt="No ads, no tracking" height="26"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/badge-encrypted.png"><img src="assets/readme/light/badge-encrypted.png" alt="Encrypted mail" height="26"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/badge-m3e.png"><img src="assets/readme/light/badge-m3e.png" alt="Material 3 Expressive" height="26"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/badge-platforms.png"><img src="assets/readme/light/badge-platforms.png" alt="Linux, Windows and Android" height="26"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/badge-agpl.png"><img src="assets/readme/light/badge-agpl.png" alt="AGPL-3.0" height="26"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/badge-lang.png"><img src="assets/readme/light/badge-lang.png" alt="English and Polish" height="26"></picture>
</p>

</div>

Origami is a mail app for your own mail accounts, on Linux, Windows and Android. You type your email address and password, and it finds the rest: the servers, the settings, the right way to connect. Your mail comes to your device, and there's no Origami account, no ads and no tracking.

It's colourful on purpose. Every sender and folder gets a shape and a colour of its own, the open message wears its sender's colour, and on Omarchy the whole app follows your desktop theme. It reads and writes encrypted mail (OpenPGP), keeps IMAP mail in step both ways, puts all your addresses one click apart, and speaks English and Polish.

<h3 id="screenshots"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/h-screenshots.png"><img src="assets/readme/light/h-screenshots.png" alt="Screenshots" width="100%"></picture></h3>

<div align="center">
<img src="design/screenshots/en-dark-conversation.png" width="100%" alt="Origami on the desktop, dark, a conversation open">
<img src="design/screenshots/en-dark-unified.png" width="49%" alt="All inboxes: two accounts together">
<img src="design/screenshots/en-light-newsletter.png" width="49%" alt="An HTML newsletter in the light look">
<br><br>
<img src="design/screenshots/phone/1-inbox.png" width="19%" alt="Inbox on a phone">
<img src="design/screenshots/phone/2-conversation.png" width="19%" alt="A conversation on a phone">
<img src="design/screenshots/phone/3-folders.png" width="19%" alt="Folders and accounts on a phone">
<img src="design/screenshots/phone/4-compose.png" width="19%" alt="Writing, with address suggestions">
<img src="design/screenshots/phone/6-dark-conversation.png" width="19%" alt="A conversation, dark">
<br>
<sub>The mail in these pictures is made up (<code>design/demo-mail.py</code>).</sub>
</div>

<h3 id="features"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/h-features.png"><img src="assets/readme/light/h-features.png" alt="Features" width="100%"></picture></h3>

<div align="center">
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/card-setup.png"><img src="assets/readme/light/card-setup.png" alt="Set up in seconds" width="48%"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/card-accounts.png"><img src="assets/readme/light/card-accounts.png" alt="All your accounts" width="48%"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/card-encryption.png"><img src="assets/readme/light/card-encryption.png" alt="Encrypted mail" width="48%"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/card-sync.png"><img src="assets/readme/light/card-sync.png" alt="In step everywhere" width="48%"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/card-search.png"><img src="assets/readme/light/card-search.png" alt="Finds anything" width="48%"></picture>
<picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/card-yours.png"><img src="assets/readme/light/card-yours.png" alt="Yours, not ours" width="48%"></picture>
</div>

<details>
<summary><b>Everything it does, keys and where things live</b></summary>

### Set up your mail

Enter your email address and password, and add your name if you want it to appear on messages you send. Continue checks that Origami can receive and send mail before it saves the account. To add another account, open Settings and choose **Add another account**. On the first run, Origami can also use an account from Evolution and copy old mail from Evolution or Thunderbird.

Origami tries its built-in provider list, Mozilla's Thunderbird ISPDB, your provider's two autoconfig addresses, a DNS MX lookup, and then the usual mail server names. The setup websites and DNS receive only the domain after `@`. Your email address and password are used to sign in over an encrypted connection to the candidate mail servers. When the provider publishes only POP, automatic setup keeps the server's copy of your mail. See [PRIVACY.md](PRIVACY.md).

Use **Advanced setup** if you have your own server settings. Gmail, Yahoo and iCloud can require an app password, and Origami links to the provider's instructions when the password you entered is refused. Outlook.com or Microsoft 365 accounts that require Microsoft sign-in cannot connect with a password alone. Proton Mail needs Proton Mail Bridge and Advanced setup.

**Settings** starts with accounts, appearance and language, a signature, and an encryption switch for each account. Turn on **Show advanced settings** at the bottom to edit server details, mail checks, reading and picture preferences, encryption keys, and keyboard shortcuts.

### Material 3 Expressive, in your theme's colours

Origami goes all in on [Material 3 Expressive](https://m3.material.io): heavy, wide, round headlines (Google Sans Flex), every folder and sender in a colour and shape of its own, the open message wearing its sender's colour like a cover, filter chips for unread, flagged and attachments, a vivid floating toolbar with Reply beside it, a navigation rail that folds to icons in narrower windows, shapes that morph and turn, a wavy progress line while mail is checked, and spring motion (reduced when the system asks).

Its colours are Material dynamic colour in the Expressive variant, which turns the secondary and tertiary hues away from the seed, plus eight pastel hues harmonised with it. On [Omarchy](https://omarchy.org) the current theme's accent is the seed, so the whole scheme follows when you switch themes, light or dark as the theme is. Elsewhere it uses its own sea-green seed and the system's light or dark. Settings also offers always light or always dark, in the same colours. The scheme comes from [`material-colors`](https://crates.io/crates/material-colors) (a port of Google's material-color-utilities), so contrast is the Material spec's.

### Where things live on Linux

| What | Where |
|---|---|
| Settings | `~/.config/origami/config.toml` |
| Mail (Maildir++, Inbox is the root) | `~/.local/share/origami/mail` for the first account, `mail-<address>` for others |
| Which server messages were fetched | `~/.local/share/origami/fetch-state/` |
| IMAP UID mappings and pending changes | `~/.local/share/origami/imap-sync/<account-id>/` |
| Search index, header cache | `~/.local/share/origami/index/`, `cache/messages.json` (both rebuilt when deleted) |
| Password | the system keyring (Secret Service), `application=origami` |

Windows uses `%APPDATA%\origami` for settings and mail. Passwords are stored in Windows Credential Manager. Windows Maildirs use `!2,` for the flags in filenames. Setup can import local Thunderbird mail from `%APPDATA%\Thunderbird\Profiles`.

Android keeps settings and mail in the app's private data directory. Passwords are encrypted with an AES-GCM key held by Android Keystore. The ciphertext stays in private, non-backed-up storage. Attachment saves use the system document picker, where you can choose Downloads. Picked attachments are copied into private storage so saved drafts can still access them later. While the app is closed, Android WorkManager checks your accounts in the background when a network connection is available and posts a notification for new mail (you can turn this off in Settings, Reading). Android limits periodic background work to at least every 15 minutes and may delay checks in battery saver. Importing from other mail apps is outside this port.

Over POP3, mail stays on the server for `keep_days` (default 14) after Origami fetches it, then it's deleted there; `0` keeps it. IMAP keeps folder moves, read status, stars and replied flags in sync. Moving a message, emptying Trash or Junk, and sending a downloaded draft also update the server. Local changes take effect immediately and wait in a queue when offline. Mail expunged on the server stays in local Trash until you empty it. On Gmail, archiving removes the Inbox label and leaves the message in All Mail. Turn off the switch in Advanced Settings → Accounts or set `sync_to_server = false` to copy Inbox, Sent, Drafts and Junk without changing the server. Pending changes resume if you turn sync back on. Origami checks every `check_minutes` (default 5) and checks the IMAP account sooner after a local change.

| Key | Does | Key | Does |
|---|---|---|---|
| `j` / `k` | next / previous | `e` | archive |
| `/` | search | `#`, Delete | to Trash |
| `c` | new message, or carry on with a draft | `v` | move to a folder |
| `r` | reply | `!` | junk / not junk |
| `a` | reply to all | `u` | unread / read |
| `f` | forward | `s` | flag |
| `z` | undo the last move | `R` | check for mail now |
| `,` | Settings | `?` | the tour |
| `` ` `` | next account | Ctrl+1 … Ctrl+9 | straight to that account |

With more than one account, each has its avatar at the top of the rail with its unread count; a click, `` ` `` or Ctrl+1 … Ctrl+9 switches, and each account comes back to the folder you left it in. The rail shows that account's folders, the list says which account it is, and a new message goes out from it. The + beside the avatars adds another account. The first entry, All inboxes (Ctrl+0), puts every account's folders together; each message there carries its account's name, and replies, moves and flags happen in that account.

You write in plain text. A reply to an HTML message, or a forward of one, also goes out as HTML with the original's formatting and pictures kept inside the quote; if you change the quoted text, it goes as plain text.

While writing, Ctrl+Enter sends and Esc closes, keeping the draft in Drafts. To, Cc and Bcc suggest people from your mail as you type (people you've written to first); ↑/↓ pick and Enter or Tab takes one.

Search takes words (the start of a word is enough, accents don't matter) and these filters: `from:anna`, `to:`, `subject:`, `has:attachment`, `is:unread`, `is:flagged`, `after:2026-10`, `before:2026-10-15`. It looks in the folder you're in; `in:all` (or the All folders chip) looks in every folder of the account, and `in:sent` in one other folder. Results from another folder carry its name.

Origami speaks English and Polish: Settings (`,`), Look, Language follows the system or picks one.

**Encryption (OpenPGP).** Turn on **Encrypt mail when I can** in Settings, Encryption to make a key and automatically encrypt and sign mail when Origami knows a key for everyone it goes to. Turning the switch off keeps your key so you can still open encrypted mail. Advanced Settings lets you import, export and remove keys. Mail you send carries your public key in an `Autocrypt:` header, and Origami learns other people's keys the same way, or from a file. The Encrypt button lets you choose for each message. Mail encrypted to you opens as usual, with "Encrypted" and the signature's verdict next to the sender. Keys live in `openpgp/` in the data folder; the passphrase of your own key is in the system's password store.

HTML mail is shown in a sandboxed frame without scripts. Pictures sent inside a message show; pictures from the internet stay blocked until you allow them for the message or the sender.

For development, `ORIGAMI_MAILDIR=/path` reads a Maildir as it is (no setup, no fetching), `ORIGAMI_CONFIG_DIR` / `ORIGAMI_DATA_DIR` move the settings and the store, and `ORIGAMI_OFFLINE=1` never checks for mail. `design/demo-mail.py OUT [en|pl]` writes a made-up mailbox with two accounts for screenshots.

</details>

<h3 id="download"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/h-download.png"><img src="assets/readme/light/h-download.png" alt="Download" width="100%"></picture></h3>

| | Get it | Notes |
|---|---|---|
| **Linux** | [AppImage](https://github.com/qwerpik/origami/releases/latest) for any distribution, [.deb](https://github.com/qwerpik/origami/releases/latest) for Debian and Ubuntu | AUR (`origami-mail-bin`) and Flathub are on their way |
| **Windows** | [Installer](https://github.com/qwerpik/origami/releases/latest) | Not signed yet: Windows asks "Windows protected your PC". Choose More info, then Run anyway. |
| **Android** | Google Play is on its way | Android 7 and later |

<h3 id="build"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/h-build.png"><img src="assets/readme/light/h-build.png" alt="Build from source" width="100%"></picture></h3>

Origami is written in Rust: [Tauri 2](https://tauri.app) for the app shell, [Leptos](https://leptos.dev) for the interface, compiled to WebAssembly.

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
git clone https://github.com/qwerpik/origami.git && cd origami
npx @tauri-apps/cli dev          # run it
npx @tauri-apps/cli build        # packages for this system
```

Tests, Android and Windows builds, packaging and the code's layout are in [docs/DEVELOPING.md](docs/DEVELOPING.md). What's planned is in [ROADMAP.md](ROADMAP.md).

<h3 id="faq"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/readme/dark/h-faq.png"><img src="assets/readme/light/h-faq.png" alt="Questions" width="100%"></picture></h3>

<details>
<summary><b>Questions and answers</b></summary>
<br>

* **Is it free?** Yes. No price, no ads, no subscription, no account.
* **Does Origami see my mail?** No. It runs on your device and talks only to your own mail servers (and to a website when you open a link or allow its pictures). See [PRIVACY.md](PRIVACY.md).
* **Gmail?** Yes, with an app password. Setup tells you when you need one and links to where you make it.
* **Outlook.com?** Accounts that need the Microsoft sign-in page can't connect with a password yet.
* **Proton Mail?** Through Proton Mail Bridge, with Advanced setup.
* **Can I move from Thunderbird or Evolution?** Yes. Setup on Linux copies your old mail over without duplicates.
* **Is it on my phone and my computer at the same time?** Yes. With IMAP both stay in step.
* **I used it when it was called glassmail.** Your settings, mail and saved password carry over by themselves on first start.

</details>

## Licence

Origami is free software under the [GNU Affero General Public License, version 3 only](LICENSE). If you share a changed version, or run one for others over a network, you have to publish its source under the same licence. The name and the icon stay with the project; see [TRADEMARKS.md](TRADEMARKS.md). Copyright © 2026 qwerpik.

## Credits

- [Google Sans Flex](https://fonts.google.com/specimen/Google+Sans+Flex), SIL Open Font License 1.1 (`public/fonts/OFL.txt`)
- [Material Symbols](https://fonts.google.com/icons) (Rounded), Apache License 2.0
- [`material-colors`](https://crates.io/crates/material-colors), MIT or Apache-2.0
