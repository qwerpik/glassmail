# glassmail

A mail client under glass. Written in Rust: [Tauri 2](https://tauri.app) for the desktop shell, [Leptos](https://leptos.dev) for the interface.

**Status: v0.4.** glassmail fetches your mail itself, over POP3 or IMAP (Gmail works with an app password), into its own Maildir, with the password in the system keyring. The first run takes over an account Evolution already has or sets up a new one, copies your old mail from Evolution and Thunderbird without duplicates, and ends with a short tour. Archive, Trash, Junk and any folder, each with Undo; links open in the browser, attachments open or save. Every shortcut can be changed in Settings (`,`). Writing and sending come next: see [ROADMAP.md](ROADMAP.md).

## Looks like your desktop

On [Omarchy](https://omarchy.org) glassmail takes the current theme's colours and wallpaper, Hyprland's corner rounding and gaps, and the system monospace font, and follows them when you switch themes. Text contrast is checked against every theme. Elsewhere it uses its own sea-glass palette. Setup also offers always light or always dark.

## Where things live

| What | Where |
|---|---|
| Settings | `~/.config/glassmail/config.toml` |
| Mail (Maildir++, Inbox is the root) | `~/.local/share/glassmail/mail` |
| Which server messages were fetched | `~/.local/share/glassmail/pop3-<address>.json` |
| Password | the system keyring (Secret Service), `application=glassmail` |

Over POP3, mail stays on the server for `keep_days` (default 14) after glassmail fetches it, then it's deleted there; `0` keeps it. IMAP copies Inbox, Sent, Drafts and Junk and never changes anything on the server. glassmail checks every `check_minutes` (default 5) and watches the Maildir, so changes show at once.

| Key | Does | Key | Does |
|---|---|---|---|
| `j` / `k` | next / previous | `e` | archive |
| `/` | search | `#`, Delete | to Trash |
| `u` | unread / read | `v` | move to a folder |
| `s` | flag | `!` | junk / not junk |
| `z` | undo the last move | `r` | check for mail now |
| `,` | Settings | `?` | the tour |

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
| `src-tauri/src/maildir.rs` | Reading a Maildir, MIME parsing, flags |
| `src-tauri/src/fetch.rs`, `pop3.rs`, `imap_fetch.rs`, `store.rs` | Checking mail over POP3 or IMAP and storing it |
| `src-tauri/src/watch.rs` | Watching the Maildir for changes |
| `src-tauri/src/import.rs` | Finding and copying Evolution and Thunderbird mail |
| `src-tauri/src/config.rs`, `secrets.rs`, `desktop.rs` | Settings, keyring, the desktop's look |
| `src/onboarding.rs`, `src/tour.rs` | First run and the tour |
| `src/settings.rs`, `src/keys.rs` | Settings and keyboard shortcuts |
| `styles/tokens.css` | Design tokens, generated from `design/tokens.json` |
| `styles/glass.css` | Glass material and components (`gm-*` classes) |
| `styles/app.css` | App layout |

## Credits

- [Geist](https://vercel.com/font) by Vercel, SIL Open Font License 1.1 (`public/fonts/OFL.txt`)
- [Lucide](https://lucide.dev) icons, ISC licence
