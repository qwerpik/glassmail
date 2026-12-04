# Changelog

## 0.8.0 (5 December 2026)

The first public release.

**glassmail is now called Origami.** The old name came from the liquid-glass look the app no longer has. On first start Origami moves the old settings and mail folders (`~/.config/glassmail`, `~/.local/share/glassmail`) to `origami`, finds the saved password under either name, and still reads drafts saved before. `glassmail-update` now runs `origami-update`.

### New

- **Setup with just an email and a password.** Origami finds the servers itself (a list of common providers, Thunderbird's provider database, the provider's own settings, DNS) and checks both receiving and sending before it saves. Gmail and others that need an app password say so, with the link.
- **Simple Settings.** Accounts, look, language, signature and one encryption switch. Everything else is one switch away, under Show advanced settings.
- **IMAP keeps the server in step.** Reading, stars, moves and deletes in Origami change the mail on the server, and changes made elsewhere show up here. Offline changes wait and go out later. A message deleted on the server only moves to Trash here.
- **Encrypted mail (OpenPGP).** Make a key for an account or import yours in Settings, Encryption. Origami learns people's keys from their mail (Autocrypt) or a file, opens mail encrypted to you, checks signatures, and sends encrypted and signed mail when everyone it goes to has a key. Tested against GnuPG in both directions.
- **New mail on Android while the app is closed.** A check at least every 15 minutes when online, with a notification. It can be turned off.
- **Android's top and bottom bars follow the app's light or dark look.**

## 0.7.0 (4 December 2026)

Built but never published on its own; everything here ships in 0.8.0.

### New

- **Windows and Android.** Origami now runs on Windows (installer) and on Android 7 and later, besides Linux. On a phone it shows one screen at a time: folders, the list, the message, with the Back gesture between them.
- **Several accounts, quickly.** Each account has an avatar at the top of the rail with its unread count. Click one, press Ctrl+1 to Ctrl+9, or `` ` `` for the next. Each account comes back to the folder you left it in, and new mail goes out from the account you're looking at.
- **All inboxes.** The first entry above the accounts (Ctrl+0) shows every account's mail together, each message tagged with its account.
- **Search in all folders.** `in:all` or the All folders chip searches every folder of the account; `in:sent` searches one other folder.
- **HTML replies.** A reply to, or forward of, an HTML message keeps the original's formatting and pictures inside the quote. Scripts and pictures from the internet are left out.
- **Polish.** The whole interface in Polish (Settings, Look, Language), including what Origami writes into replies and forwards.
- **Packages.** AppImage, .deb, Flatpak and an AUR recipe for Linux, an installer for Windows, an app bundle for Google Play.

### Better

- Rows ease in and out of the selection, and messages unfold in a conversation.
- Screen readers: the list follows the open message and reads out unread, flagged and attachments; Settings and dialogs take focus when they open.
- The wavy progress line no longer jumps at every tile seam.
- Titles use the font's normal width.

### Fixed

- Empty Trash could empty the Trash of an account other than the one it asked about.
- POP3 could delete a message on the server that Origami never downloaded, when two accounts had similar addresses.
- Moving a message into a folder that already held a file of the same name replaced that file.
- Two accounts' messages with the same file name could stand in for each other.
- Reply right after switching messages could quote the previous conversation.
- A message the server accepted could be reported as failed, and sending again delivered it twice.

### Upgrading from 0.6

Your settings, mail and password stay where they are. On first start Origami gives each account a permanent id and moves its fetch history next to it; nothing is downloaded twice and nothing is deleted early.
