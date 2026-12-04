# glassmail

A mail client in Material 3 Expressive. Written in Rust: [Tauri 2](https://tauri.app) for the desktop shell, [Leptos](https://leptos.dev) for the interface.

**Status: v0.7.0.** glassmail fetches your mail itself, over POP3 or IMAP (Gmail works with an app password), into its own Maildir, with the password in the system keyring, for as many accounts as you like. It writes and sends too: new messages, replies and forwards with quoting, drafts kept while you type, attachments from the picker or dropped on the window, a signature, and a copy of everything sent in Sent. Replies are grouped into conversations, and search goes through the whole text with filters like `from:` and `has:attachment`. The first run takes over an account Evolution already has or sets up a new one, copies your old mail from Evolution and Thunderbird without duplicates, and ends with a short tour. Every shortcut can be changed in Settings (`,`). What's next: see [ROADMAP.md](ROADMAP.md).

![glassmail in the dark look, a conversation open](design/screenshots/en-dark-conversation.png)

| | |
|---|---|
| ![All inboxes: two accounts together](design/screenshots/en-dark-unified.png) | ![An HTML newsletter in the light look](design/screenshots/en-light-newsletter.png) |
| ![The same conversation in Polish](design/screenshots/pl-light-conversation.png) | |

The mail in these pictures is made up (`design/demo-mail.py`).

## Set up your mail

Enter your email address and password, and add your name if you want it to appear on messages you send. Continue checks that glassmail can receive and send mail before it saves the account. To add another account, open Settings and choose **Add another account**. On the first run, glassmail can also use an account from Evolution and copy old mail from Evolution or Thunderbird.

glassmail tries its built-in provider list, Mozilla's Thunderbird ISPDB, your provider's two autoconfig addresses, a DNS MX lookup, and then the usual mail server names. The setup websites and DNS receive only the domain after `@`. Your email address and password are used to sign in over an encrypted connection to the candidate mail servers. When the provider publishes only POP, automatic setup keeps the server's copy of your mail. See [PRIVACY.md](PRIVACY.md).

Use **Advanced setup** if you have your own server settings. Gmail, Yahoo and iCloud can require an app password, and glassmail links to the provider's instructions when the password you entered is refused. Outlook.com or Microsoft 365 accounts that require Microsoft sign-in cannot connect with a password alone. Proton Mail needs Proton Mail Bridge and Advanced setup.

**Settings** starts with accounts, appearance and language, a signature, and an encryption switch for each account. Turn on **Show advanced settings** at the bottom to edit server details, mail checks, reading and picture preferences, encryption keys, and keyboard shortcuts.

## Material 3 Expressive, in your theme's colours

glassmail goes all in on [Material 3 Expressive](https://m3.material.io): heavy, wide, round headlines (Google Sans Flex), every folder and sender in a colour and shape of its own, the open message wearing its sender's colour like a cover, filter chips for unread, flagged and attachments, a vivid floating toolbar with Reply beside it, a navigation rail that folds to icons in narrower windows, shapes that morph and turn, a wavy progress line while mail is checked, and spring motion (reduced when the system asks).

Its colours are Material dynamic colour in the Expressive variant, which turns the secondary and tertiary hues away from the seed, plus eight pastel hues harmonised with it. On [Omarchy](https://omarchy.org) the current theme's accent is the seed, so the whole scheme follows when you switch themes, light or dark as the theme is. Elsewhere it uses its own sea-green seed and the system's light or dark. Settings also offers always light or always dark, in the same colours. The scheme comes from [`material-colors`](https://crates.io/crates/material-colors) (a port of Google's material-color-utilities), so contrast is the Material spec's.

## Where things live on Linux

| What | Where |
|---|---|
| Settings | `~/.config/glassmail/config.toml` |
| Mail (Maildir++, Inbox is the root) | `~/.local/share/glassmail/mail` for the first account, `mail-<address>` for others |
| Which server messages were fetched | `~/.local/share/glassmail/fetch-state/` |
| IMAP UID mappings and pending changes | `~/.local/share/glassmail/imap-sync/<account-id>/` |
| Search index, header cache | `~/.local/share/glassmail/index/`, `cache/messages.json` (both rebuilt when deleted) |
| Password | the system keyring (Secret Service), `application=glassmail` |

Windows uses `%APPDATA%\glassmail` for settings and mail. Passwords are stored in Windows Credential Manager. Windows Maildirs use `!2,` for the flags in filenames. Setup can import local Thunderbird mail from `%APPDATA%\Thunderbird\Profiles`.

Android keeps settings and mail in the app's private data directory. Passwords are encrypted with an AES-GCM key held by Android Keystore. The ciphertext stays in private, non-backed-up storage. Attachment saves use the system document picker, where you can choose Downloads. Picked attachments are copied into private storage so saved drafts can still access them later. While the app is closed, Android WorkManager checks your accounts in the background when a network connection is available and posts a notification for new mail (you can turn this off in Settings, Reading). Android limits periodic background work to at least every 15 minutes and may delay checks in battery saver. Importing from other mail apps is outside this port.

Over POP3, mail stays on the server for `keep_days` (default 14) after glassmail fetches it, then it's deleted there; `0` keeps it. IMAP keeps folder moves, read status, stars and replied flags in sync. Moving a message, emptying Trash or Junk, and sending a downloaded draft also update the server. Local changes take effect immediately and wait in a queue when offline. Mail expunged on the server stays in local Trash until you empty it. On Gmail, archiving removes the Inbox label and leaves the message in All Mail. Turn off the switch in Advanced Settings → Accounts or set `sync_to_server = false` to copy Inbox, Sent, Drafts and Junk without changing the server. Pending changes resume if you turn sync back on. glassmail checks every `check_minutes` (default 5) and checks the IMAP account sooner after a local change.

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

glassmail speaks English and Polish: Settings (`,`), Look, Language follows the system or picks one.

**Encryption (OpenPGP).** Turn on **Encrypt mail when I can** in Settings, Encryption to make a key and automatically encrypt and sign mail when glassmail knows a key for everyone it goes to. Turning the switch off keeps your key so you can still open encrypted mail. Advanced Settings lets you import, export and remove keys. Mail you send carries your public key in an `Autocrypt:` header, and glassmail learns other people's keys the same way, or from a file. The Encrypt button lets you choose for each message. Mail encrypted to you opens as usual, with "Encrypted" and the signature's verdict next to the sender. Keys live in `openpgp/` in the data folder; the passphrase of your own key is in the system's password store.

HTML mail is shown in a sandboxed frame without scripts. Pictures sent inside a message show; pictures from the internet stay blocked until you allow them for the message or the sender.

For development, `GLASSMAIL_MAILDIR=/path` reads a Maildir as it is (no setup, no fetching), `GLASSMAIL_CONFIG_DIR` / `GLASSMAIL_DATA_DIR` move the settings and the store, and `GLASSMAIL_OFFLINE=1` never checks for mail. `design/demo-mail.py OUT [en|pl]` writes a made-up mailbox with two accounts for screenshots.

## Develop

Needs Rust with the `wasm32-unknown-unknown` target, [Trunk](https://trunkrs.dev) and the Tauri CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
npx @tauri-apps/cli dev      # or: cargo tauri dev
```

### IMAP round-trip test

Start a fresh GreenMail 2.1.3 standalone instance for each run. Its IMAP listener is on loopback port 3143. Use a separate terminal for the test.

```sh
java -Dgreenmail.setup.test.imap -Dgreenmail.hostname=127.0.0.1 \
  -Dgreenmail.users='glassmail:glassmail@localhost' \
  -jar /path/to/greenmail-standalone-2.1.3.jar
```

```sh
scratch=$(mktemp -d)
export GLASSMAIL_CONFIG_DIR="$scratch/config" GLASSMAIL_DATA_DIR="$scratch/data"
export XDG_CONFIG_HOME="$scratch/xdg-config" XDG_DATA_HOME="$scratch/xdg-data"
export XDG_STATE_HOME="$scratch/xdg-state" XDG_CACHE_HOME="$scratch/xdg-cache"
GLASSMAIL_TEST_IMAP_PORT=3143 cargo test -p glassmail imap_round_trip -- --ignored --nocapture
```

### Automatic setup round-trip test

On Linux, use a fresh scratch directory and run GreenMail with a test certificate for `127.0.0.1`. The test trusts the temporary CA through `SSL_CERT_FILE`, tries a wrong password, then checks both encrypted mail connections and saves the account. It uses an in-memory password store for the test account.

```sh
scratch=$(mktemp -d)
export GLASSMAIL_CONFIG_DIR="$scratch/config" GLASSMAIL_DATA_DIR="$scratch/data"
export XDG_CONFIG_HOME="$scratch/xdg-config" XDG_DATA_HOME="$scratch/xdg-data"
export XDG_STATE_HOME="$scratch/xdg-state" XDG_CACHE_HOME="$scratch/xdg-cache"

openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=glassmail test CA' \
  -keyout "$scratch/ca.key" -out "$scratch/ca.pem"
openssl req -new -newkey rsa:2048 -nodes -subj '/CN=localhost' \
  -keyout "$scratch/server.key" -out "$scratch/server.csr"
printf 'subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' > "$scratch/localhost.ext"
openssl x509 -req -in "$scratch/server.csr" -CA "$scratch/ca.pem" -CAkey "$scratch/ca.key" \
  -CAcreateserial -days 1 -extfile "$scratch/localhost.ext" -out "$scratch/server.pem"
openssl pkcs12 -export -in "$scratch/server.pem" -inkey "$scratch/server.key" -certfile "$scratch/ca.pem" \
  -name greenmail -passout pass:changeit -out "$scratch/greenmail.p12"

java -Dgreenmail.hostname=127.0.0.1 -Dgreenmail.imaps.port=23114 -Dgreenmail.smtps.port=23115 \
  -Dgreenmail.users='glassmail:glassmail-fixture@example.test' -Dgreenmail.users.login=email \
  -Dgreenmail.tls.keystore.file="$scratch/greenmail.p12" -jar /path/to/greenmail-standalone-2.1.3.jar &
greenmail_pid=$!
# Once GreenMail reports it has started:
SSL_CERT_FILE="$scratch/ca.pem" GLASSMAIL_TEST_IMAPS_PORT=23114 GLASSMAIL_TEST_SMTPS_PORT=23115 \
  cargo test -p glassmail easy_setup_round_trip -- --ignored --nocapture
kill "$greenmail_pid"
```

### Linux and Windows packages

```sh
# Linux, with the Tauri system dependencies listed in .github/workflows/ci.yml
npx -y @tauri-apps/cli@2.12.4 build --bundles appimage,deb

# On Windows
npx -y @tauri-apps/cli@2.12.4 build --bundles nsis

# From Linux, with cargo-xwin, LLVM and makensis installed
rustup target add x86_64-pc-windows-msvc
npx -y @tauri-apps/cli@2.12.4 build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis
```

Packages are under `target/release/bundle/` for native builds and `target/x86_64-pc-windows-msvc/release/bundle/` when cross-compiling. Use `--no-bundle` in place of `--bundles …` for the plain binary. Windows uses Microsoft Edge WebView2 Runtime.

The v0.7.0 app ID moves WebView storage to a new directory on Linux and Windows. Desktop accounts and mail still use the glassmail directories listed above. Android treats the new package as a separate app with its own mailbox, settings, and keys.

The [source PKGBUILD](packaging/arch/PKGBUILD) builds from git. The [glassmail-bin recipe](packaging/arch/glassmail-bin/PKGBUILD) extracts the x86_64 Debian release asset. After publishing that asset, fill in its SHA-256 checksum, verify the URL, and regenerate `.SRCINFO` with `makepkg --printsrcinfo > .SRCINFO`.

### Flatpak

The [Flatpak manifest](packaging/flatpak/io.github.qwerpik.glassmail.yml) uses GNOME 50. With the GNOME SDK, Rust and Node SDK extensions, and [flatpak-cargo-generator](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo) available, run from the repository root.

```sh
python3 /path/to/flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json
flatpak-builder --user --install-deps-from=flathub --force-clean flatpak-build packaging/flatpak/io.github.qwerpik.glassmail.yml
```

The generator pins the crate downloads so Cargo and Trunk can run offline inside the build sandbox. Regenerate the file when `Cargo.lock` changes. Keep the WASM standard library in the manifest in sync with the Rust SDK extension and the wasm-bindgen download in sync with `Cargo.lock`. For Flathub submission, replace the local source directory with a pinned release source and add hosted screenshots to the AppStream metadata. The sandbox stores its profile separately under `~/.var/app/io.github.qwerpik.glassmail/`.

### Android builds

Install JDK 17 and the Android SDK command-line tools. Set `JAVA_HOME` to the JDK and `ANDROID_HOME` to the SDK. The release targets API 36 and supports Android 7.0 (API 24) and later on arm64 and x86_64.

```sh
export PATH="$JAVA_HOME/bin:$PATH"
export NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
"$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" --licenses
"$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" \
  'platform-tools' 'platforms;android-36' 'build-tools;36.0.0' 'ndk;28.2.13676358'
rustup target add aarch64-linux-android x86_64-linux-android
npx -y @tauri-apps/cli@2.12.4 android build --aab --apk --target aarch64 x86_64
```

The AAB and APK are under `src-tauri/gen/android/app/build/outputs/`. Release builds are unsigned by default. For local testing, add `--debug --apk` and omit `--aab` to build a debug-signed APK. The Play package is `io.github.qwerpik.glassmail`. Update `bundle.android.versionCode` for each Play release using `major * 1000000 + minor * 1000 + patch` (7000 for v0.7.0).

For Google Play, create an upload key outside the checkout and keep a backup.

```sh
packaging/android/make-upload-key.sh /private/path/glassmail-upload.p12
```

Set `GLASSMAIL_KEYSTORE`, `GLASSMAIL_KEYSTORE_PASSWORD`, `GLASSMAIL_KEY_ALIAS`, and `GLASSMAIL_KEY_PASSWORD`. Alternatively, put `storeFile`, `storePassword`, `keyAlias`, and `keyPassword` in the ignored `src-tauri/gen/android/keystore.properties`. Use the same password for both password fields with the PKCS12 key from the script. Rebuild and upload the signed AAB to a Play Console test track using [Play App Signing](https://developer.android.com/studio/publish/app-signing#app-signing-google-play). R8 is disabled because the app uses Java/Kotlin methods and classes through JNI and reflection.

The [release workflow](.github/workflows/release.yml) builds these five Android, Linux, and Windows artifacts on a `v*` tag and attaches them to a draft GitHub release. To enable Android signing in CI, configure `GLASSMAIL_KEYSTORE_BASE64` with the base64-encoded keystore and set the three password and alias secrets above.

## Layout

| Path | What |
|---|---|
| `src/` | Interface (Leptos, compiled to WebAssembly) |
| `src-tauri/src/maildir.rs` | Reading a Maildir, MIME parsing, flags, conversations, the header cache |
| `src-tauri/src/send.rs` | Drafts, replies, forwards, sending over SMTP |
| `src-tauri/src/index.rs` | Full-text search (tantivy) |
| `src-tauri/src/fetch.rs`, `pop3.rs`, `imap_fetch.rs`, `store.rs` | Checking mail over POP3 or IMAP and storing it |
| `src-tauri/src/imap_sync.rs`, `imap_sync/` | IMAP UID mappings, server reconciliation and the offline queue |
| `src-tauri/src/watch.rs` | Watching the Maildir for changes |
| `src-tauri/src/import.rs` | Finding and copying Evolution and Thunderbird mail |
| `src-tauri/src/config.rs`, `secrets.rs`, `desktop.rs` | Settings, keyring, the desktop's look |
| `src/onboarding.rs`, `src/tour.rs` | First run and the tour |
| `src/settings.rs`, `src/keys.rs` | Settings and keyboard shortcuts |
| `src/compose.rs` | Writing a message |
| `styles/tokens.css` | Fallback colours, shapes, springs and type; generated by `design/tokens.py` |
| `styles/material.css` | Material 3 Expressive components (`gm-*` classes) |
| `styles/app.css` | App layout |

## Privacy

glassmail collects nothing and talks only to your own mail servers (and to websites when you open a link or allow pictures). The full policy, as Google Play asks for it, is in [PRIVACY.md](PRIVACY.md).

## Licence

glassmail is free software: you can use, study, share and change it under the [GNU Affero General Public License, version 3 only](LICENSE). If you share a changed version, or run one for others over a network, you have to publish its source under the same licence. The name and the icon are not part of the licence; see [TRADEMARKS.md](TRADEMARKS.md). Copyright © 2026 qwerpik.

## Credits

- [Google Sans Flex](https://fonts.google.com/specimen/Google+Sans+Flex), SIL Open Font License 1.1 (`public/fonts/OFL.txt`)
- [Material Symbols](https://fonts.google.com/icons) (Rounded), Apache License 2.0
- [`material-colors`](https://crates.io/crates/material-colors), MIT or Apache-2.0
