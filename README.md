# glassmail

A mail client in Material 3 Expressive. Written in Rust: [Tauri 2](https://tauri.app) for the desktop shell, [Leptos](https://leptos.dev) for the interface.

**Status: v0.6.** glassmail fetches your mail itself, over POP3 or IMAP (Gmail works with an app password), into its own Maildir, with the password in the system keyring, for as many accounts as you like. It writes and sends too: new messages, replies and forwards with quoting, drafts kept while you type, attachments from the picker or dropped on the window, a signature, and a copy of everything sent in Sent. Replies are grouped into conversations, and search goes through the whole text with filters like `from:` and `has:attachment`. The first run takes over an account Evolution already has or sets up a new one, copies your old mail from Evolution and Thunderbird without duplicates, and ends with a short tour. Every shortcut can be changed in Settings (`,`). What's next: see [ROADMAP.md](ROADMAP.md).

## Material 3 Expressive, in your theme's colours

glassmail goes all in on [Material 3 Expressive](https://m3.material.io): heavy, wide, round headlines (Google Sans Flex), every folder and sender in a colour and shape of its own, the open message wearing its sender's colour like a cover, filter chips for unread, flagged and attachments, a vivid floating toolbar with Reply beside it, a navigation rail that folds to icons in narrower windows, shapes that morph and turn, a wavy progress line while mail is checked, and spring motion (reduced when the system asks).

Its colours are Material dynamic colour in the Expressive variant, which turns the secondary and tertiary hues away from the seed, plus eight pastel hues harmonised with it. On [Omarchy](https://omarchy.org) the current theme's accent is the seed, so the whole scheme follows when you switch themes, light or dark as the theme is. Elsewhere it uses its own sea-green seed and the system's light or dark. Setup and Settings also offer always light or always dark, in the same colours. The scheme comes from [`material-colors`](https://crates.io/crates/material-colors) (a port of Google's material-color-utilities), so contrast is the Material spec's.

## Where things live

| What | Where |
|---|---|
| Settings | `~/.config/glassmail/config.toml` |
| Mail (Maildir++, Inbox is the root) | `~/.local/share/glassmail/mail` for the first account, `mail-<address>` for others |
| Which server messages were fetched | `~/.local/share/glassmail/pop3-<address>.json`, `imap-<address>.json` |
| Search index, header cache | `~/.local/share/glassmail/index/`, `cache/messages.json` (both rebuilt when deleted) |
| Password | the system keyring (Secret Service), `application=glassmail` |

Over POP3, mail stays on the server for `keep_days` (default 14) after glassmail fetches it, then it's deleted there; `0` keeps it. IMAP copies Inbox, Sent, Drafts and Junk and never changes anything on the server. glassmail checks every `check_minutes` (default 5) and watches the Maildir, so changes show at once.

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

With more than one account, each has its avatar at the top of the rail with its unread count; a click, `` ` `` or Ctrl+1 … Ctrl+9 switches, and each account comes back to the folder you left it in. The rail shows that account's folders, the list says which account it is, and a new message goes out from it. The + beside the avatars adds another account.

You write in plain text. A reply to an HTML message, or a forward of one, also goes out as HTML with the original's formatting and pictures kept inside the quote; if you change the quoted text, it goes as plain text.

While writing, Ctrl+Enter sends and Esc closes, keeping the draft in Drafts. To, Cc and Bcc suggest people from your mail as you type (people you've written to first); ↑/↓ pick and Enter or Tab takes one.

Search takes words (the start of a word is enough, accents don't matter) and these filters: `from:anna`, `to:`, `subject:`, `has:attachment`, `is:unread`, `is:flagged`, `after:2026-10`, `before:2026-10-15`. It looks in the folder you're in; `in:all` (or the All folders chip) looks in every folder of the account, and `in:sent` in one other folder. Results from another folder carry its name.

HTML mail is shown in a sandboxed frame without scripts. Pictures sent inside a message show; pictures from the internet stay blocked until you allow them for the message or the sender.

For development, `GLASSMAIL_MAILDIR=/path` reads a Maildir as it is (no setup, no fetching), and `GLASSMAIL_CONFIG_DIR` / `GLASSMAIL_DATA_DIR` move the settings and the store.

## Develop

Needs Rust with the `wasm32-unknown-unknown` target, [Trunk](https://trunkrs.dev) and the Tauri CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
npx @tauri-apps/cli dev      # or: cargo tauri dev
```

Release build: `npx @tauri-apps/cli build --no-bundle` (binary in `target/release/glassmail`).

## Layout

| Path | What |
|---|---|
| `src/` | Interface (Leptos, compiled to WebAssembly) |
| `src-tauri/src/maildir.rs` | Reading a Maildir, MIME parsing, flags, conversations, the header cache |
| `src-tauri/src/send.rs` | Drafts, replies, forwards, sending over SMTP |
| `src-tauri/src/index.rs` | Full-text search (tantivy) |
| `src-tauri/src/fetch.rs`, `pop3.rs`, `imap_fetch.rs`, `store.rs` | Checking mail over POP3 or IMAP and storing it |
| `src-tauri/src/watch.rs` | Watching the Maildir for changes |
| `src-tauri/src/import.rs` | Finding and copying Evolution and Thunderbird mail |
| `src-tauri/src/config.rs`, `secrets.rs`, `desktop.rs` | Settings, keyring, the desktop's look |
| `src/onboarding.rs`, `src/tour.rs` | First run and the tour |
| `src/settings.rs`, `src/keys.rs` | Settings and keyboard shortcuts |
| `src/compose.rs` | Writing a message |
| `styles/tokens.css` | Fallback colours, shapes, springs and type; generated by `design/tokens.py` |
| `styles/material.css` | Material 3 Expressive components (`gm-*` classes) |
| `styles/app.css` | App layout |

## Credits

- [Google Sans Flex](https://fonts.google.com/specimen/Google+Sans+Flex), SIL Open Font License 1.1 (`public/fonts/OFL.txt`)
- [Material Symbols](https://fonts.google.com/icons) (Rounded), Apache License 2.0
- [`material-colors`](https://crates.io/crates/material-colors), MIT or Apache-2.0
