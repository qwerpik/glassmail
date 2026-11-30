# Google Play listing

## English

**App name** (30 characters at most)

glassmail

**Short description** (80 characters at most)

Your mail in bold Material colour. POP3, IMAP, no ads, no tracking, open source.

**Full description**

glassmail is a mail app for your own mail accounts. It fetches your mail over POP3 or IMAP, keeps it on your phone, and sends through your account's own server. There is no glassmail account, no ads and no tracking.

What you get:

- Several accounts, with a fast switch between them and one inbox for all of them
- Conversations: replies sit together, your own replies included
- Search that finds words by their start, without needing accents, with filters like from:, has:attachment, after: and in:all
- Replies and forwards that keep the original's formatting
- Pictures from the internet blocked until you allow them, so senders can't see when you read their mail
- Drafts saved while you type, attachments from your files
- Material 3 Expressive design in light or dark, in English or Polish

Gmail works with an app password over IMAP. glassmail is free software under the GNU AGPL 3.0; the source is on GitHub.

## Polski

**Nazwa aplikacji**

glassmail

**Krótki opis** (najwyżej 80 znaków)

Poczta w kolorach Material. POP3, IMAP, bez reklam i śledzenia, otwarty kod.

**Pełny opis**

glassmail to aplikacja do poczty z twoich własnych kont. Pobiera pocztę przez POP3 albo IMAP, trzyma ją na telefonie i wysyła przez serwer twojego konta. Nie ma konta glassmail, reklam ani śledzenia.

Co dostajesz:

- Kilka kont, szybkie przełączanie między nimi i jedną skrzynkę dla wszystkich
- Rozmowy: odpowiedzi są razem, twoje też
- Wyszukiwanie po początku słowa, bez polskich znaków, z filtrami jak from:, has:attachment, after: i in:all
- Odpowiedzi i przekazania, które zachowują wygląd oryginału
- Obrazy z internetu zablokowane, dopóki na nie nie pozwolisz, więc nadawca nie wie, kiedy czytasz jego list
- Szkice zapisywane w trakcie pisania, załączniki z twoich plików
- Wygląd Material 3 Expressive, jasny albo ciemny, po polsku albo po angielsku

Gmail działa przez IMAP z hasłem do aplikacji. glassmail to wolne oprogramowanie na licencji GNU AGPL 3.0, a kod jest na GitHubie.

## Data safety form

- Data collected: none.
- Data shared: none.
- Data is encrypted in transit: yes (TLS to the user's own mail servers).
- Users can request data deletion: not applicable, nothing is collected; on Android, uninstalling removes everything glassmail stored on the device.
- Privacy policy URL: the `PRIVACY.md` page of the public repository (for example https://github.com/qwerpik/glassmail/blob/main/PRIVACY.md).

## Category and tags

Category: Communication. Tags: email, mail client, IMAP, POP3, privacy.

## Graphics

- App icon, 512×512: `graphics/icon-512.png` (from `design/icon.svg`: `rsvg-convert -w 512 -h 512 design/icon.svg -o packaging/play/graphics/icon-512.png`).
- Feature graphic, 1024×500: `graphics/feature-1024x500.png`, drawn by `graphics/feature.html`. Render it from the repository root with `chromium --headless=new --allow-file-access-from-files --screenshot=$PWD/packaging/play/graphics/feature-1024x500.png --window-size=1024,500 file://$PWD/packaging/play/graphics/feature.html`.
- Phone screenshots (at least two): `graphics/phone-*.png`, taken on an emulator with the made-up mailbox from `design/demo-mail.py`.
