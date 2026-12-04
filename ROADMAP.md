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

## v0.2 — Own mailbox (leave Evolution) ✅

- [x] Account setup screen: address, server, port, security; test the connection before saving
- [x] Password in the system keyring (Secret Service), never in a file
- [x] POP3 fetch into glassmail's own Maildir (`~/.local/share/glassmail/mail`), keep on server for N days, then delete
- [x] UIDL cache, so nothing is downloaded twice, and Message-ID checks, so nothing is stored twice
- [x] One-time import of the Evolution and Thunderbird stores, de-duplicated by Message-ID
- [x] Take over an account Evolution already has (server, login and its saved password), and switch Evolution's copy off
- [x] Watch the Maildir for changes instead of polling (new mail, another app, by hand)
- [x] Desktop notification for new mail; "Updated 14:53" in the sidebar checks now
- [x] IMAP as a second account type: copies Inbox, Sent, Drafts and Junk, read-only on the server
- [x] Gmail, step 1: setup explains POP with an app password, or forwarding Gmail to another address
- [x] Gmail, step 2a: a Gmail account over IMAP with an app password, Sent and Spam included
- [ ] Gmail, step 2b: Google sign-in (OAuth) instead of an app password; needs a registered Google client

## v0.3 — Settings and first run ✅

- [x] Settings window in the glass style, also reachable with `,`; arrow keys switch tabs, Ctrl+Enter saves
- [x] Keyboard shortcuts: every action with its key, change any of them, clashes flagged, reset to defaults
- [x] Look: follow the desktop, or always light, or always dark; HTML mail in dark mode on or off by default
- [x] Pictures: always ask, always load, or never; the list of trusted senders, with remove
- [x] Mail: account and server, how often to check, how long POP mail stays on the server, mark as read on open (right away, after 3 seconds, or never)
- [x] Settings live in `~/.config/glassmail/config.toml`, so they can sit in your dotfiles
- [x] First run: a welcome on your own wallpaper, then connect your mail (the v0.2 account setup) or point at an existing Maildir
- [x] First run: pick the look with a live preview (desktop, light, dark)
- [x] First run: a short interactive tour of the sidebar, search, the list and the reading pane, with their keys; skippable, `?` replays it

## v0.4 — Everyday actions ✅

- [x] Archive, move to Trash, move to any folder (typing a new name makes it), Empty Trash and Empty Junk with a confirmation
- [x] Undo toast for every move; `z` undoes
- [x] Shortcuts: `e` archive, `#` or Delete to Trash, `v` move, `!` junk, `z` undo, `r` check now, `,` Settings
- [x] Links open in the browser; attachments open with their app or save to Downloads (programs only save)
- [x] Junk folder with "Not junk"; `!` marks a message as junk

## v0.5 — Write and send ✅

- [x] Compose sheet, slides over the reading pane (solid: it holds text, so no glass)
- [x] Reply, reply all, forward with quoting; forwards keep the attachments
- [x] SMTP send (`lettre`, TLS or STARTTLS), copy saved to Sent, the answered message marked replied or forwarded
- [x] Drafts saved while typing; `c` in Drafts carries on with one
- [x] Attachments from the file picker or dropped on the window
- [x] Signature (Settings → Writing)
- [x] The sending server comes from Evolution when an account is taken over, else it's guessed; Check connection tries both servers

## v0.6 — Scale ✅

- [x] Full-text search index (`tantivy`) with `from:`, `to:`, `subject:`, `has:attachment`, `is:unread`, `is:flagged`, `after:` and `before:`
- [x] Virtualised list for folders with 10,000+ messages, and a header cache so they open fast (10,000 in about two seconds)
- [x] Conversations (threading by References / In-Reply-To) across folders, your replies in Sent included; can be turned off
- [x] Multiple accounts in one sidebar, each with its own Maildir; add and remove them in Settings
- [x] `imap` 3, without the old `imap-proto` that newer Rust will reject

## Material 3 Expressive ✅

The liquid-glass look is replaced (glass's own items under Design polish are dropped).

- [x] Colours: Material dynamic colour (Content variant, 2025 spec) seeded by the Omarchy theme's accent, for light and dark; glassmail's own seed elsewhere
- [x] Google Sans Flex (round axis on headlines) and Material Symbols Rounded, filled for the current folder
- [x] Expanded navigation rail with a New message FAB; folds to a collapsed rail with badges below 1200 px
- [x] List and reading pane as rounded surface panes; rows with avatars in Expressive shapes
- [x] Floating toolbar with a Reply FAB; split buttons for attachments; snackbar; plain tooltips
- [x] Dialogs, primary tabs, outlined text fields, switches, radio cards in connected groups
- [x] State layers, shapes that change when pressed, Expressive spring motion, a morphing loading indicator
- [x] HTML mail on a rounded paper card (white, or inverted white in the dark look)
- [x] Louder pass: Expressive scheme variant, eight harmonised hues for senders and folders, heavy wide round headlines, the open message's cover in its sender's colour, filter chips, a wavy progress line, shape art in the empty reading pane and blobs on the first run

## v0.7 — Next

- [x] Address suggestions while typing To, Cc or Bcc: people you've written to first, then by how often and how lately they turn up; no-reply senders and your own addresses left out; arrows pick, Enter or Tab takes one
- [x] Fast account switch: avatars with unread counts at the top of the rail, `` ` `` for the next account, Ctrl+1 … Ctrl+9 for one; each account keeps the folder it was left in, and new mail goes out from the account shown
- [x] Search across all folders: `in:all` or the All folders chip, `in:<folder>` for one other folder; results say where they are, and every action works on them where they are
- [x] HTML replies and forwards that keep the original's formatting and pictures inside the quote (plain text if you edit the quote); a draft remembers what it answers
- [x] Unified Inbox for all accounts: an All inboxes entry above the account avatars (Ctrl+0, and first in the `` ` `` round), every folder of every account together, each row tagged with its account, and every action done in that row's account

## v0.8 — Encryption and sync

- [x] OpenPGP: a key per account (made here or imported), people's keys from Autocrypt or a file, PGP/MIME and inline messages decrypted, signatures checked, mail sent encrypted and signed when everyone has a key; works with GnuPG both ways
- [x] Two-way IMAP sync for read status, stars, replied flags, folders and deletions, with an offline queue and a copy-only switch per account
- [x] Android background mail checks with WorkManager (at least every 15 minutes, when connected) and new mail notifications while the app is closed
- [x] Email-and-password setup with automatic server discovery, plus simple Settings with an Advanced switch

## Design polish (alongside)

- [x] App icon in Material 3 Expressive: a cookie-shaped envelope with a sun badge (`design/icon.py` writes `design/icon.svg`)
- ~~Refraction on the action bar (WebGL), the "liquid" part of liquid glass~~ (dropped with the glass look)
- ~~Optional see-through window with compositor blur (Hyprland, KDE, GNOME)~~ (dropped with the glass look)
- [x] Theme follows the desktop (Omarchy colours, light or dark per theme)
- [x] Theme setting: follow the desktop, or force light or dark
- [x] Unslop pass: quiet neutral glass, 4px grid, weights 400/500, the desktop's monospace for dates and counts
- [x] Sheet and selection animations, respecting reduced motion: sheets, dialogs, the toolbar and the cover come in on springs, rows take and lose the selection smoothly with a hover layer, messages unfold in a conversation (closing still cuts)
- [x] Accessibility pass: the message list is one focusable listbox that follows the open row, rows read out unread, flagged, attachments and another folder, folders read their unread count, Settings and dialogs take focus when they open (Cancel first where it deletes), a visible focus ring everywhere; colours come from Material's own contrast levels in both themes
- [x] Translations, Polish first: Settings, Look, Language (follow the system, English or Polski); the whole interface, plural forms, folder names and dates, known errors from the backend, and the reply line, forward header and notification glassmail writes

## Release

- [x] Licence: AGPL-3.0-only, with the name and icon kept for the project (`TRADEMARKS.md`)
- [x] CI: build, `clippy`, tests on every push (`.github/workflows/ci.yml`; runs once the repository is pushed)
- [x] Packages: AUR (`glassmail-bin` recipe, and `packaging/arch` from git), Flatpak (manifest), AppImage, Debian and a Windows installer
- [x] Android release build for Google Play (`.aab`, API 36), signing from a key kept outside the repository
- [x] Screenshots for the README, from a made-up mailbox (`design/demo-mail.py`), and the Play graphics
- [ ] A short launch video
- [ ] Make the repository public and announce it
