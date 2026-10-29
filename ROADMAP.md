# Roadmap

Each version is usable on its own. Order matters: glassmail fetches its own mail before it
moves or deletes any, so it never fights another client over the same files, and so it
works for people who don't use Evolution. (Flags are the exception: they live in the file
name, which every Maildir client reads, so read/unread and flags already work in v0.1.)

## v0.1 — Reader ✅

- [x] Read a local Maildir++ tree (Evolution's store by default, `GLASSMAIL_MAILDIR` to override)
- [x] Folders with unread counts, message list, reading pane
- [x] Search as you type: word starts, any case, no diacritics needed; sender hits first
- [x] Opening a message marks it read; `u` toggles unread, `s` toggles the flag
- [x] Keyboard: ↑/↓ or j/k through the list, `/` search, Esc clears it
- [x] HTML mail in a sandboxed frame without scripts; follows the dark theme, with a switch back to the original colours
- [x] Pictures sent inside a message show in place, not as attachments
- [x] Pictures from the internet are blocked (they tell the sender you opened it) until you choose "Load pictures" or "Always for this sender"
- [x] Icon buttons say what they do, and their key, on hover
- [x] Looks like your desktop: Omarchy theme colours and wallpaper, Hyprland corners and gaps, the system monospace font; its own palette elsewhere
- [x] Glass only on navigation (sidebar, action bar); mail on solid ground
- [x] Picks up new mail and theme changes every minute

## v0.2 — Own mailbox (leave Evolution) ✅ mostly

- [x] Account setup screen: address, server, port, security; test the connection before saving
- [x] Password in the system keyring (Secret Service), never in a file
- [x] POP3 fetch into glassmail's own Maildir (`~/.local/share/glassmail/mail`), keep on server for N days, then delete
- [x] UIDL cache, so nothing is downloaded twice, and Message-ID checks, so nothing is stored twice
- [x] One-time import of the Evolution and Thunderbird stores, de-duplicated by Message-ID
- [x] Take over an account Evolution already has (server, login and its saved password), and switch Evolution's copy off
- [ ] Watch the Maildir for changes instead of polling
- [x] Desktop notification for new mail; "Updated 14:53" in the sidebar checks now
- [ ] IMAP as a second account type
- [x] Gmail, step 1: setup explains POP with an app password, or forwarding Gmail to another address
- [ ] Gmail, step 2: add a Gmail account directly (IMAP with Google sign-in / OAuth), including Sent and labels

## v0.3 — Settings and first run

- [ ] Settings window in the glass style, also reachable with `,`
- [ ] Keyboard shortcuts: every action with its key, change any of them, clashes flagged, reset to defaults
- [ ] Look: follow the desktop, or always light, or always dark; HTML mail in dark mode on or off by default
- [ ] Pictures: always ask, always load, or never; the list of trusted senders, with remove
- [ ] Mail: how often to check, mark as read on open (right away, after a few seconds, or never)
- [x] Settings live in `~/.config/glassmail/config.toml`, so they can sit in your dotfiles (account and look so far)
- [x] First run: a welcome on your own wallpaper, then connect your mail (the v0.2 account setup) or point at an existing Maildir
- [x] First run: pick the look with a live preview (desktop, light, dark)
- [x] First run: a short interactive tour of the sidebar, search, the list and the reading pane, with their keys; skippable, `?` replays it

## v0.4 — Everyday actions

- [ ] Archive, delete to Trash, move to folder, Empty Trash
- [ ] Undo toast for every destructive action
- [ ] Shortcuts: `e` archive, `#` delete
- [ ] Links open in the browser; attachments open or save
- [ ] Junk folder with "Not junk"

## v0.5 — Write and send

- [ ] Compose sheet (glass, slides over the reading pane)
- [ ] Reply, reply all, forward with quoting
- [ ] SMTP send (`lettre`), copy saved to Sent
- [ ] Drafts saved while typing
- [ ] Attachments by drag and drop
- [ ] Signature

## v0.6 — Scale

- [ ] Full-text search index (`tantivy`) with `from:`, `has:attachment`, date ranges
- [ ] Virtualised list for folders with 10,000+ messages
- [ ] Conversations (threading by References / In-Reply-To)
- [ ] Multiple accounts in one sidebar

## Design polish (alongside)

- [x] App icon in the sea-glass style (`design/icon.svg`)
- [ ] Refraction on the action bar (WebGL), the "liquid" part of liquid glass
- [ ] Optional see-through window with compositor blur (Hyprland, KDE, GNOME)
- [x] Theme follows the desktop (Omarchy colours, light or dark per theme)
- [ ] Theme setting: follow the desktop, or force light or dark
- [ ] Sheet and selection animations, respecting reduced motion
- [ ] Accessibility pass: screen reader labels, focus order, contrast in both themes
- [ ] Translations, Polish first

## Release

- [ ] Choose a licence (MIT/Apache-2.0 or GPL-3.0)
- [ ] CI: build, `clippy`, tests on every push
- [ ] Packages: AUR (`glassmail-bin`), Flatpak, AppImage
- [ ] Screenshots and a short launch video for the README
- [ ] Make the repository public and announce it
