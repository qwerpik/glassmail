# Roadmap

Each version is usable on its own. Order matters: glassmail fetches its own mail before it
changes any, so it never fights another client over the same files, and so it works for
people who don't use Evolution.

## v0.1 — Reader ✅

- [x] Read a local Maildir++ tree (Evolution's store by default, `GLASSMAIL_MAILDIR` to override)
- [x] Folders with unread counts, message list, reading pane
- [x] Search over sender, subject and preview text
- [x] Keyboard: ↑/↓ or j/k through the list, Esc clears search
- [x] HTML mail in a sandboxed frame: no scripts, no remote content
- [x] Glass design system: tokens, three glass weights, light and dark, Geist, Lucide
- [x] Picks up new mail every minute

## v0.2 — Own mailbox (leave Evolution)

- [ ] Account setup screen: address, server, port, security; test the connection before saving
- [ ] Password in the system keyring (Secret Service), never in a file
- [ ] POP3 fetch into glassmail's own Maildir (`~/.local/share/glassmail/`), keep on server for N days, then delete (today's behaviour)
- [ ] UIDL cache, so nothing is downloaded twice
- [ ] One-time import of the Evolution and Thunderbird stores, de-duplicated by Message-ID
- [ ] Watch the Maildir for changes instead of polling
- [ ] Desktop notification for new mail
- [ ] IMAP as a second account type

## v0.3 — Everyday actions

- [ ] Mark as read when opened (Maildir flag in the file name), mark unread
- [ ] Flag, archive, delete to Trash, move to folder, Empty Trash
- [ ] Undo toast for every destructive action
- [ ] Shortcuts: `e` archive, `#` delete, `s` flag, `u` unread, `/` search
- [ ] "Load remote images" per message and per sender
- [ ] Links open in the browser; attachments open or save
- [ ] Junk folder with "Not junk"

## v0.4 — Write and send

- [ ] Compose sheet (glass, slides over the reading pane)
- [ ] Reply, reply all, forward with quoting
- [ ] SMTP send (`lettre`), copy saved to Sent
- [ ] Drafts saved while typing
- [ ] Attachments by drag and drop
- [ ] Signature

## v0.5 — Scale

- [ ] Full-text search index (`tantivy`) with `from:`, `has:attachment`, date ranges
- [ ] Virtualised list for folders with 10,000+ messages
- [ ] Conversations (threading by References / In-Reply-To)
- [ ] Multiple accounts in one sidebar

## Design polish (alongside)

- [x] App icon in the sea-glass style (`design/icon.svg`)
- [ ] Refraction on the toolbar capsule (WebGL), the "liquid" part of liquid glass
- [ ] Optional see-through window with compositor blur (Hyprland, KDE, GNOME)
- [ ] Theme: follow system, or force light or dark
- [ ] Sheet and selection animations, respecting reduced motion
- [ ] Accessibility pass: screen reader labels, focus order, contrast in both themes
- [ ] Translations, Polish first

## Release

- [ ] Choose a licence (MIT/Apache-2.0 or GPL-3.0)
- [ ] CI: build, `clippy`, tests on every push
- [ ] Packages: AUR (`glassmail-bin`), Flatpak, AppImage
- [ ] Screenshots and a short launch video for the README
- [ ] Make the repository public and announce it
