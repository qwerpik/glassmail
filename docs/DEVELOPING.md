# Developing Origami

Needs Rust with the `wasm32-unknown-unknown` target, [Trunk](https://trunkrs.dev) and the Tauri CLI.

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
npx @tauri-apps/cli dev      # or: cargo tauri dev
```

## IMAP round-trip test

Start a fresh GreenMail 2.1.3 standalone instance for each run. Its IMAP listener is on loopback port 3143. Use a separate terminal for the test.

```sh
java -Dgreenmail.setup.test.imap -Dgreenmail.hostname=127.0.0.1 \
  -Dgreenmail.users='Origami:origami@localhost' \
  -jar /path/to/greenmail-standalone-2.1.3.jar
```

```sh
scratch=$(mktemp -d)
export ORIGAMI_CONFIG_DIR="$scratch/config" ORIGAMI_DATA_DIR="$scratch/data"
export XDG_CONFIG_HOME="$scratch/xdg-config" XDG_DATA_HOME="$scratch/xdg-data"
export XDG_STATE_HOME="$scratch/xdg-state" XDG_CACHE_HOME="$scratch/xdg-cache"
ORIGAMI_TEST_IMAP_PORT=3143 cargo test -p origami imap_round_trip -- --ignored --nocapture
```

## Automatic setup round-trip test

On Linux, use a fresh scratch directory and run GreenMail with a test certificate for `127.0.0.1`. The test trusts the temporary CA through `SSL_CERT_FILE`, tries a wrong password, then checks both encrypted mail connections and saves the account. It uses an in-memory password store for the test account.

```sh
scratch=$(mktemp -d)
export ORIGAMI_CONFIG_DIR="$scratch/config" ORIGAMI_DATA_DIR="$scratch/data"
export XDG_CONFIG_HOME="$scratch/xdg-config" XDG_DATA_HOME="$scratch/xdg-data"
export XDG_STATE_HOME="$scratch/xdg-state" XDG_CACHE_HOME="$scratch/xdg-cache"

openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=Origami test CA' \
  -keyout "$scratch/ca.key" -out "$scratch/ca.pem"
openssl req -new -newkey rsa:2048 -nodes -subj '/CN=localhost' \
  -keyout "$scratch/server.key" -out "$scratch/server.csr"
printf 'subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n' > "$scratch/localhost.ext"
openssl x509 -req -in "$scratch/server.csr" -CA "$scratch/ca.pem" -CAkey "$scratch/ca.key" \
  -CAcreateserial -days 1 -extfile "$scratch/localhost.ext" -out "$scratch/server.pem"
openssl pkcs12 -export -in "$scratch/server.pem" -inkey "$scratch/server.key" -certfile "$scratch/ca.pem" \
  -name greenmail -passout pass:changeit -out "$scratch/greenmail.p12"

java -Dgreenmail.hostname=127.0.0.1 -Dgreenmail.imaps.port=23114 -Dgreenmail.smtps.port=23115 \
  -Dgreenmail.users='Origami:origami-fixture@example.test' -Dgreenmail.users.login=email \
  -Dgreenmail.tls.keystore.file="$scratch/greenmail.p12" -jar /path/to/greenmail-standalone-2.1.3.jar &
greenmail_pid=$!
# Once GreenMail reports it has started:
SSL_CERT_FILE="$scratch/ca.pem" ORIGAMI_TEST_IMAPS_PORT=23114 ORIGAMI_TEST_SMTPS_PORT=23115 \
  cargo test -p origami easy_setup_round_trip -- --ignored --nocapture
kill "$greenmail_pid"
```

## Linux and Windows packages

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

The v0.7.0 app ID moves WebView storage to a new directory on Linux and Windows. Desktop accounts and mail still use the Origami directories listed above. Android treats the new package as a separate app with its own mailbox, settings, and keys.

The [source PKGBUILD](packaging/arch/PKGBUILD) builds from git. The [origami-bin recipe](packaging/arch/origami-bin/PKGBUILD) extracts the x86_64 Debian release asset. After publishing that asset, fill in its SHA-256 checksum, verify the URL, and regenerate `.SRCINFO` with `makepkg --printsrcinfo > .SRCINFO`.

## Flatpak

The [Flatpak manifest](packaging/flatpak/io.github.qwerpik.origami.yml) uses GNOME 50. With the GNOME SDK, Rust and Node SDK extensions, and [flatpak-cargo-generator](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo) available, run from the repository root.

```sh
python3 /path/to/flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json
flatpak-builder --user --install-deps-from=flathub --force-clean flatpak-build packaging/flatpak/io.github.qwerpik.origami.yml
```

The generator pins the crate downloads so Cargo and Trunk can run offline inside the build sandbox. Regenerate the file when `Cargo.lock` changes. Keep the WASM standard library in the manifest in sync with the Rust SDK extension and the wasm-bindgen download in sync with `Cargo.lock`. For Flathub submission, replace the local source directory with a pinned release source and add hosted screenshots to the AppStream metadata. The sandbox stores its profile separately under `~/.var/app/io.github.qwerpik.origami/`.

## Android builds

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

The AAB and APK are under `src-tauri/gen/android/app/build/outputs/`. Release builds are unsigned by default. For local testing, add `--debug --apk` and omit `--aab` to build a debug-signed APK. The Play package is `io.github.qwerpik.origami`. Update `bundle.android.versionCode` for each Play release using `major * 1000000 + minor * 1000 + patch` (7000 for v0.7.0).

For Google Play, create an upload key outside the checkout and keep a backup.

```sh
packaging/android/make-upload-key.sh /private/path/origami-upload.p12
```

Set `ORIGAMI_KEYSTORE`, `ORIGAMI_KEYSTORE_PASSWORD`, `ORIGAMI_KEY_ALIAS`, and `ORIGAMI_KEY_PASSWORD`. Alternatively, put `storeFile`, `storePassword`, `keyAlias`, and `keyPassword` in the ignored `src-tauri/gen/android/keystore.properties`. Use the same password for both password fields with the PKCS12 key from the script. Rebuild and upload the signed AAB to a Play Console test track using [Play App Signing](https://developer.android.com/studio/publish/app-signing#app-signing-google-play). R8 is disabled because the app uses Java/Kotlin methods and classes through JNI and reflection.

The [release workflow](.github/workflows/release.yml) builds these five Android, Linux, and Windows artifacts on a `v*` tag and attaches them to a draft GitHub release. To enable Android signing in CI, configure `ORIGAMI_KEYSTORE_BASE64` with the base64-encoded keystore and set the three password and alias secrets above.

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
