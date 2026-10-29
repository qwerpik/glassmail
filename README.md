# glassmail

A mail client under glass. Written in Rust: [Tauri 2](https://tauri.app) for the desktop shell, [Leptos](https://leptos.dev) for the interface.

**Status: v0.1.** glassmail reads a local Maildir: folders, message list, reading pane, search. Opening a message marks it read, `u` marks it unread and `s` flags it. These are Maildir flags in the file name, so other mail apps see them too. Nothing is ever moved or deleted. Sending and moving mail come next: see [ROADMAP.md](ROADMAP.md).

## Looks like your desktop

On [Omarchy](https://omarchy.org) glassmail takes the current theme's colours and wallpaper, Hyprland's corner rounding and gaps, and the system monospace font, and follows them when you switch themes. Text contrast is checked against every theme. Elsewhere it uses its own sea-glass palette.

## Mailbox

By default glassmail reads the local store of Evolution (Flatpak):

```
~/.var/app/org.gnome.Evolution/data/evolution/mail/local
```

Point it at any other Maildir++ tree with `GLASSMAIL_MAILDIR=/path/to/maildir`. The root is Inbox, every `.Name` folder is another mailbox.

HTML mail is shown in a sandboxed frame: no scripts, and no remote content (images, fonts, tracking pixels) is loaded.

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
| `src-tauri/src/maildir.rs` | Read-only Maildir reader and MIME parsing |
| `styles/tokens.css` | Design tokens, generated from `design/tokens.json` |
| `styles/glass.css` | Glass material and components (`gm-*` classes) |
| `styles/app.css` | App layout |

## Credits

- [Geist](https://vercel.com/font) by Vercel, SIL Open Font License 1.1 (`public/fonts/OFL.txt`)
- [Lucide](https://lucide.dev) icons, ISC licence
