//! The interface's language: English, or Polish. Text is written in English
//! in the code and goes through [`t`] (or [`tf`] when it has `{}` in it);
//! in Polish those look themselves up here. The choice lives in config.toml
//! (`[look] language`), with a copy in the webview's storage so the first
//! frame is already in the right language; "auto" follows the system.

use std::{
    fmt::Display,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::api::Language;

static POLISH: AtomicBool = AtomicBool::new(false);
const STORED: &str = "glassmail-language";

/// Picks the language before anything is drawn.
pub fn init() {
    let stored = storage().and_then(|s| s.get_item(STORED).ok().flatten());
    let choice = match stored.as_deref() {
        Some("pl") => Language::Pl,
        Some("en") => Language::En,
        _ => Language::Auto,
    };
    set(resolve(choice));
    let system_polish = resolve(Language::Auto);
    // Before mount_to_body there is no Leptos executor yet, so the browser's own one runs this.
    wasm_bindgen_futures::spawn_local(async move { crate::api::set_webview_language(system_polish).await });
}

/// Applies the language from Settings; true when the window must be drawn
/// again (it changed).
pub fn apply(choice: Language) -> bool {
    let value = match choice {
        Language::Auto => "auto",
        Language::En => "en",
        Language::Pl => "pl",
    };
    // Without storage a reload would start in the old language again (and
    // again), so the window is only drawn again when the choice was kept.
    let kept = storage().is_some_and(|s| s.set_item(STORED, value).is_ok() && s.get_item(STORED).ok().flatten().as_deref() == Some(value));
    let polish = resolve(choice);
    let changed = polish != POLISH.load(Ordering::Relaxed);
    set(polish);
    changed && kept
}

pub fn polish() -> bool {
    POLISH.load(Ordering::Relaxed)
}

fn resolve(choice: Language) -> bool {
    match choice {
        Language::Pl => true,
        Language::En => false,
        Language::Auto => web_sys::window().and_then(|w| w.navigator().language()).is_some_and(|l| l.to_lowercase().starts_with("pl")),
    }
}

fn set(polish: bool) {
    POLISH.store(polish, Ordering::Relaxed);
    if let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
        let _ = root.set_attribute("lang", if polish { "pl" } else { "en" });
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// `text` in the interface's language.
pub fn t(text: &'static str) -> &'static str {
    if polish() { pl(text).unwrap_or(text) } else { text }
}

/// `template` in the interface's language, with each `{}` filled in turn.
pub fn tf(template: &'static str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut parts = t(template).split("{}");
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for (i, part) in parts.enumerate() {
        if let Some(arg) = args.get(i) {
            out.push_str(&arg.to_string());
        }
        out.push_str(part);
    }
    out
}

/// A folder's name to show; folders are named in English on disk.
pub fn folder(name: &str) -> String {
    if !polish() {
        return name.to_string();
    }
    match name {
        "Inbox" => "Odebrane",
        "Drafts" => "Szkice",
        "Sent" => "Wysłane",
        "Archive" => "Archiwum",
        "Trash" => "Kosz",
        "Junk" => "Spam",
        other => other,
    }
    .to_string()
}

/// "1 message", "3 messages"; in Polish "1 wiadomość", "3 wiadomości", "5 wiadomości".
pub fn count(n: usize, word: &str) -> String {
    if !polish() {
        return if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") };
    }
    let [one, few, many] = match word {
        "message" => ["wiadomość", "wiadomości", "wiadomości"],
        "result" => ["wynik", "wyniki", "wyników"],
        "copy" => ["kopia", "kopie", "kopii"],
        "folder" => ["folder", "foldery", "folderów"],
        _ => [word, word, word],
    };
    let w = match n {
        1 => one,
        n if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => few,
        _ => many,
    };
    format!("{n} {w}")
}

/// A date from the mail store ("Yesterday", "Mon 12 Oct 2026, 14:32") in Polish.
pub fn date(text: &str) -> String {
    if !polish() {
        return text.to_string();
    }
    text.split(' ')
        .map(|word| {
            let (core, tail) = word.split_at(word.trim_end_matches(',').len());
            let pl = match core {
                "Today" => "Dziś",
                "Yesterday" => "Wczoraj",
                "Mon" => "pon.",
                "Tue" => "wt.",
                "Wed" => "śr.",
                "Thu" => "czw.",
                "Fri" => "pt.",
                "Sat" => "sob.",
                "Sun" => "niedz.",
                "Jan" => "sty",
                "Feb" => "lut",
                "Mar" => "mar",
                "Apr" => "kwi",
                "May" => "maj",
                "Jun" => "cze",
                "Jul" => "lip",
                "Aug" => "sie",
                "Sep" => "wrz",
                "Oct" => "paź",
                "Nov" => "lis",
                "Dec" => "gru",
                other => other,
            };
            format!("{pl}{tail}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A message from the backend (errors and reports), in Polish where it's known.
pub fn said(text: &str) -> String {
    if !polish() {
        return text.to_string();
    }
    for (en, pl) in SAID {
        if text == *en {
            return pl.to_string();
        }
    }
    if let Some(who) = text.strip_prefix("No password for ").and_then(|r| r.strip_suffix(" in the keyring")) {
        return format!("Brak hasła do {who} w pęku kluczy");
    }
    for (en, pl) in SAID_START {
        if let Some(rest) = text.strip_prefix(en) {
            return format!("{pl}{rest}");
        }
    }
    // With several accounts a message starts with the address: "you@x.org: No password…".
    if let Some((who, rest)) = text.split_once(": ")
        && who.contains('@')
        && !who.contains(' ')
    {
        let inner = said(rest);
        if inner != rest {
            return format!("{who}: {inner}");
        }
    }
    text.to_string()
}

/// Whole backend messages.
const SAID: &[(&str, &str)] = &[
    ("Make or import a key for this account first (Settings, Encryption)", "Najpierw utwórz albo zaimportuj klucz dla tego konta (Ustawienia, Szyfrowanie)"),
    ("That passphrase doesn't unlock this key", "To hasło nie otwiera tego klucza"),
    ("This key has no email address in it", "W tym kluczu nie ma adresu e-mail"),
    ("Add someone to send it to", "Dodaj odbiorcę"),
    ("Add an account in Settings to send mail", "Dodaj konto w Ustawieniach, żeby wysyłać pocztę"),
    ("Every account needs an email address", "Każde konto potrzebuje adresu e-mail"),
    ("Enter the password for this account", "Wpisz hasło do tego konta"),
    ("This message was moved or deleted in another app", "Ta wiadomość została przeniesiona albo usunięta w innym programie"),
    ("Could not read this message", "Nie da się odczytać tej wiadomości"),
    ("Could not read this draft", "Nie da się odczytać tego szkicu"),
    ("Only web and mail links open from messages", "Z wiadomości otwierają się tylko linki do stron i adresy e-mail"),
    ("No Downloads folder", "Nie ma folderu Pobrane"),
    ("IMAP: cannot expunge while another client has messages marked for deletion", "IMAP: inny program oznaczył wiadomości do usunięcia. Poczekaj na zakończenie usuwania."),
    ("IMAP: could not read server response", "IMAP: nie udało się odczytać odpowiedzi serwera"),
    ("IMAP: invalid mailbox or search name", "IMAP: nieprawidłowa nazwa folderu lub szukana fraza"),
];

/// Backend messages that go on with a name or a reason.
const SAID_START: &[(&str, &str)] = &[
    ("Enter the password for ", "Wpisz hasło do "),
    ("Sending failed: ", "Wysyłanie się nie udało: "),
    ("The sending account is no longer configured: ", "Konto wysyłające nie jest już skonfigurowane: "),
    ("Sent, but the copy couldn't be saved in Sent: ", "Wysłano, ale nie udało się zapisać kopii w Wysłanych: "),
    ("Sent, but the old draft couldn't be removed: ", "Wysłano, ale nie udało się usunąć starego szkicu: "),
    ("Check the addresses: ", "Sprawdź adresy: "),
    ("There's no key for ", "Brak klucza dla "),
    ("This key isn't for ", "Ten klucz nie jest dla "),
    ("Not an OpenPGP secret key: ", "To nie jest prywatny klucz OpenPGP: "),
    ("Not an OpenPGP public key: ", "To nie jest publiczny klucz OpenPGP: "),
    ("This key doesn't check out: ", "Ten klucz się nie zgadza: "),
    ("Encrypting failed: ", "Szyfrowanie się nie udało: "),
    ("Can't attach ", "Nie da się załączyć "),
    ("Can't use ", "Nie da się użyć "),
    ("The search index can't be opened: ", "Nie da się otworzyć indeksu wyszukiwania: "),
    ("The search index can't be updated: ", "Nie da się odświeżyć indeksu wyszukiwania: "),
    ("IMAP sync: ", "Synchronizacja IMAP: "),
    ("IMAP: mailbox changed while checking mail: ", "IMAP: folder zmienił się podczas sprawdzania poczty: "),
    ("IMAP: mailbox changed while moving a message: ", "IMAP: folder zmienił się podczas przenoszenia wiadomości: "),
    ("IMAP: mailbox is read-only: ", "IMAP: folder jest tylko do odczytu: "),
    ("IMAP: several copies of the moved message in ", "IMAP: kilka kopii przenoszonej wiadomości w folderze "),
    ("IMAP: missing UIDVALIDITY for ", "IMAP: brak UIDVALIDITY dla folderu "),
    ("Unknown folder ", "Nieznany folder "),
];

/// The Polish interface. Keys are the English text exactly as in the code.
fn pl(en: &str) -> Option<&'static str> {
    Some(match en {
        // Folders and the rail
        "Accounts" => "Konta",
        "{}, {} unread" => "{}, nieprzeczytane: {}",
        "Add an account" => "Dodaj konto",
        "Next account ({})" => "Następne konto ({})",
        "Good morning" => "Dzień dobry",
        "Good afternoon" => "Dzień dobry",
        "Good evening" => "Dobry wieczór",
        "glassmail can’t start" => "glassmail nie może się uruchomić",
        "Folders" => "Foldery",
        "New message" => "Nowa wiadomość",
        "New message ({})" => "Nowa wiadomość ({})",
        "Check for mail now ({})" => "Sprawdź pocztę teraz ({})",
        "Settings" => "Ustawienia",
        "Settings ({})" => "Ustawienia ({})",
        "Checking for mail…" => "Sprawdzanie poczty…",
        "Checking for mail" => "Sprawdzanie poczty",
        "Updated {}" => "Zaktualizowano {}",
        // The list
        "Messages" => "Wiadomości",
        "Messages in {}" => "Wiadomości w folderze {}",
        "Empty {}" => "Opróżnij {}",
        "Empty {}?" => "Opróżnić {}?",
        "Search" => "Szukaj",
        "Search this folder; from:, has:attachment, after: and before: narrow it down, in:all looks in every folder" => {
            "Szukaj w tym folderze; from:, has:attachment, after: i before: zawężają wyniki, in:all szuka we wszystkich folderach"
        }
        "Show only" => "Pokaż tylko",
        "All inboxes" => "Wszystkie skrzynki",
        "Open folders" => "Otwórz foldery",
        "Back to messages" => "Wróć do wiadomości",
        "Close folders" => "Zamknij foldery",
        "Save attachment" => "Zapisz załącznik",
        "Unread" => "Nieprzeczytane",
        "Flagged" => "Z flagą",
        "Attachments" => "Załączniki",
        "All folders" => "Wszystkie foldery",
        "{} unread of {}" => "Nieprzeczytane: {} z {}",
        "Loading…" => "Wczytywanie…",
        "This folder is empty" => "Ten folder jest pusty",
        "Nothing matches “{}”" => "Nic nie pasuje do „{}”",
        "No subject" => "Bez tematu",
        "With attachments" => "Z załącznikami",
        "In another folder" => "W innym folderze",
        "Has attachments" => "Ma załączniki",
        // Actions and toasts
        "Message actions" => "Działania na wiadomości",
        "Reply" => "Odpowiedz",
        "Reply ({})" => "Odpowiedz ({})",
        "Reply to all" => "Odpowiedz wszystkim",
        "Reply to all ({})" => "Odpowiedz wszystkim ({})",
        "Forward" => "Przekaż dalej",
        "Forward ({})" => "Przekaż dalej ({})",
        "Mark as read" => "Oznacz jako przeczytaną",
        "Mark as unread" => "Oznacz jako nieprzeczytaną",
        "Flag" => "Oznacz flagą",
        "Remove flag" => "Usuń flagę",
        "Archive" => "Archiwizuj",
        "Move to Inbox" => "Przenieś do Odebranych",
        "Move to Trash" => "Przenieś do Kosza",
        "Move to a folder" => "Przenieś do folderu",
        "Junk" => "Spam",
        "Not junk" => "To nie spam",
        "Match the dark look" => "Dopasuj do ciemnego wyglądu",
        "Show original colours" => "Pokaż oryginalne kolory",
        "Carry on writing" => "Pisz dalej",
        "Carry on writing ({})" => "Pisz dalej ({})",
        "Moved back" => "Przeniesiono z powrotem",
        "It’s already in Trash. Empty Trash deletes it for good." => "Ta wiadomość już jest w Koszu. Opróżnienie Kosza usunie ją na zawsze.",
        "Deleted {} from {} for good" => "Usunięto na zawsze {} z folderu {}",
        "{} will be deleted for good. This can’t be undone." => "Usuniesz na zawsze {}. Tego nie da się cofnąć.",
        "Cancel" => "Anuluj",
        "Delete for good" => "Usuń na zawsze",
        "Undo" => "Cofnij",
        "Undo ({})" => "Cofnij ({})",
        "Show" => "Pokaż",
        "Archived" => "Zarchiwizowano",
        "Archived {}" => "Zarchiwizowano {}",
        "Moved to {}" => "Przeniesiono do folderu {}",
        "Moved {} to {}" => "Przeniesiono {} do folderu {}",
        "Move to" => "Przenieś do",
        "Folder" => "Folder",
        "Type to find or make a folder" => "Wpisz nazwę, żeby znaleźć albo utworzyć folder",
        "New folder “{}”" => "Nowy folder „{}”",
        // Reading
        "Message" => "Wiadomość",
        "Message body" => "Treść wiadomości",
        "Pick a message to read it" => "Wybierz wiadomość, żeby ją przeczytać",
        " and " => " i ",
        " move, " => " przesuwają, ",
        " writes, " => " pisze, ",
        " replies, " => " odpowiada, ",
        " archives, " => " archiwizuje, ",
        " opens Settings." => " otwiera Ustawienia.",
        "This message is encrypted with OpenPGP. glassmail can’t open encrypted mail yet." => {
            "Ta wiadomość jest zaszyfrowana OpenPGP. glassmail jeszcze nie otwiera zaszyfrowanej poczty."
        }
        "This message has no text" => "Ta wiadomość nie ma tekstu",
        "to " => "do ",
        "cc " => "dw ",
        "Open" => "Otwórz",
        "Save {} to Downloads" => "Zapisz {} w Pobranych",
        "Save to Downloads" => "Zapisz w Pobranych",
        "Saved {} to Downloads" => "Zapisano {} w Pobranych",
        "Pictures from the internet are blocked, so the sender can’t tell when you open this." => {
            "Obrazy z internetu są zablokowane, więc nadawca nie wie, kiedy to otwierasz."
        }
        "Load pictures" => "Wczytaj obrazy",
        "Always for {}" => "Zawsze od {}",
        // Settings
        "Look" => "Wygląd",
        "Reading" => "Czytanie",
        "Writing" => "Pisanie",
        "Pictures" => "Obrazy",
        "Keys" => "Skróty",
        "glassmail reads this Maildir and doesn’t fetch mail itself:" => "glassmail czyta ten Maildir i sam nie pobiera poczty:",
        "Maildir folder" => "Folder Maildir",
        "Add an account to fetch and send mail" => "Dodaj konto, żeby pobierać i wysyłać pocztę",
        "Connecting…" => "Łączenie…",
        "New account" => "Nowe konto",
        "Email address" => "Adres e-mail",
        "Your name" => "Imię i nazwisko",
        "Password" => "Hasło",
        "Needed for a new account" => "Potrzebne dla nowego konta",
        "Unchanged" => "Bez zmian",
        "Incoming server" => "Serwer poczty przychodzącej",
        "Protocol" => "Protokół",
        "Port" => "Port",
        "Sending server" => "Serwer poczty wychodzącej",
        "Like the incoming one" => "Jak przychodzący",
        "Security" => "Szyfrowanie",
        "User name" => "Nazwa użytkownika",
        "Check for mail" => "Sprawdzaj pocztę",
        "Every minute" => "Co minutę",
        "Every {} minutes" => "Co {} min",
        "Keep mail on the server" => "Trzymaj pocztę na serwerze",
        "1 day after fetching" => "1 dzień po pobraniu",
        "7 days after fetching" => "7 dni po pobraniu",
        "14 days after fetching" => "14 dni po pobraniu",
        "30 days after fetching" => "30 dni po pobraniu",
        "Forever" => "Zawsze",
        "Keep the server in step: reading, flags, moves and deletes here change the mail on the server too" => {
            "Synchronizuj z serwerem: odczyt, oznaczanie, przenoszenie i usuwanie wiadomości zmienia je też na serwerze"
        }
        "Check connection" => "Sprawdź połączenie",
        "Remove this account" => "Usuń to konto",
        "Removing an account stops fetching and sending for it. Its mail stays on this computer." => {
            "Po usunięciu konta glassmail przestaje pobierać i wysyłać dla niego pocztę. Poczta zostaje na tym komputerze."
        }
        "Like my desktop" => "Jak mój pulpit",
        "Light" => "Jasny",
        "Dark" => "Ciemny",
        "Language" => "Język",
        "Like my system" => "Jak w systemie",
        "Show HTML mail in dark colours in the dark look" => "Pokazuj pocztę HTML w ciemnych kolorach przy ciemnym wyglądzie",
        "The sun button in a message switches back to its own colours" => "Przycisk ze słońcem w wiadomości przywraca jej własne kolory",
        "Group messages into conversations" => "Grupuj wiadomości w rozmowy",
        "Check for mail in the background" => "Sprawdzaj pocztę w tle",
        "Android runs checks at least 15 minutes apart and may delay them in battery saver" => {
            "Android uruchamia sprawdzanie co najmniej co 15 minut i może je opóźniać w trybie oszczędzania baterii"
        }
        "Replies sit under one row, and the reading pane shows the whole exchange, your own replies included" => {
            "Odpowiedzi są w jednym wierszu, a panel czytania pokazuje całą wymianę, razem z twoimi odpowiedziami"
        }
        "Mark a message as read" => "Oznaczaj wiadomość jako przeczytaną",
        "Mark as read after a few seconds" => "Oznacz jako przeczytaną po kilku sekundach",
        "When I open it" => "Kiedy ją otworzę",
        "Right away" => "Od razu",
        "After a few seconds" => "Po kilku sekundach",
        "Only if it stays open for 3 seconds, so skimming past doesn’t count" => {
            "Tylko jeśli zostanie otwarta przez 3 sekundy, więc szybkie przeglądanie się nie liczy"
        }
        "Only when I say so" => "Tylko kiedy zechcę",
        "With the unread key or button" => "Klawiszem albo przyciskiem nieprzeczytanych",
        "Signature" => "Podpis",
        "Added under new messages and replies" => "Dodawany pod nowymi wiadomościami i odpowiedziami",
        "It goes under the usual “-- ” line, so mail apps can tell it from the message. Ctrl+Enter sends a message; Esc keeps it in Drafts." => {
            "Trafia pod zwykłą linię „-- ”, więc programy pocztowe odróżniają go od treści. Ctrl+Enter wysyła wiadomość, Esc zostawia ją w Szkicach."
        }
        "Pictures from the internet tell the sender when you open their mail" => "Obrazy z internetu mówią nadawcy, kiedy otwierasz jego pocztę",
        "Ask" => "Pytaj",
        "Blocked, with a bar to load them once or always for that sender" => "Zablokowane, z paskiem do wczytania ich raz albo zawsze od tego nadawcy",
        "Always load" => "Zawsze wczytuj",
        "Every sender can see when you open their mail" => "Każdy nadawca widzi, kiedy otwierasz jego pocztę",
        "Never load" => "Nigdy nie wczytuj",
        "No bar, no pictures from the internet" => "Bez paska i bez obrazów z internetu",
        "Trusted senders" => "Zaufani nadawcy",
        "None yet. “Always for …” in a message adds its sender here." => "Na razie nikogo. „Zawsze od …” w wiadomości dodaje tu nadawcę.",
        "Remove" => "Usuń",
        "Click a key, then press the one you want. Arrow keys and Delete always work too." => {
            "Kliknij klawisz, a potem naciśnij ten, który chcesz. Strzałki i Delete działają zawsze."
        }
        "Same key as another action; that one wins" => "Ten sam klawisz co inna czynność; działa tamta",
        "Press a key" => "Naciśnij klawisz",
        "Reset to defaults" => "Przywróć domyślne",
        "Show the tour" => "Pokaż przewodnik",
        "Save" => "Zapisz",
        // Keys
        "Next message" => "Następna wiadomość",
        "Previous message" => "Poprzednia wiadomość",
        "New message, or carry on with a draft" => "Nowa wiadomość albo dalsze pisanie szkicu",
        "Mark as unread or read" => "Oznacz jako nieprzeczytaną albo przeczytaną",
        "Flag or remove the flag" => "Dodaj albo usuń flagę",
        "Junk, or not junk" => "Spam albo nie spam",
        "Undo the last move" => "Cofnij ostatnie przeniesienie",
        "Check for mail now" => "Sprawdź pocztę teraz",
        "Open Settings" => "Otwórz Ustawienia",
        "Show the tour " => "Pokaż przewodnik ",
        "Next account (Ctrl+1 … Ctrl+9 go straight to one)" => "Następne konto (Ctrl+1 … Ctrl+9 przechodzą prosto do wybranego)",
        "Space" => "Spacja",
        // Writing
        "Draft" => "Szkic",
        "Sent" => "Wysłano",
        "Saving…" => "Zapisywanie…",
        "Saved in Drafts" => "Zapisano w Szkicach",
        "Draft deleted" => "Usunięto szkic",
        "Suggestions" => "Podpowiedzi",
        "Close" => "Zamknij",
        "Close, keeping the draft (Esc)" => "Zamknij i zachowaj szkic (Esc)",
        "From" => "Od",
        "To" => "Do",
        "Cc and Bcc" => "DW i UDW",
        "Cc" => "DW",
        "Bcc" => "UDW",
        "Subject" => "Temat",
        "Remove {}" => "Usuń {}",
        "Attach" => "Załącz",
        "or drop files on the window" => "albo upuść pliki na okno",
        "Delete draft" => "Usuń szkic",
        "Send (Ctrl+Enter)" => "Wyślij (Ctrl+Enter)",
        "Sending…" => "Wysyłanie…",
        "Send" => "Wyślij",
        // Simple setup and Settings
        "Your name (optional)" => "Imię i nazwisko (opcjonalnie)",
        "Looking for your mail server…" => "Szukam serwera poczty…",
        "Checking your password…" => "Sprawdzam hasło…",
        "Advanced setup" => "Konfiguracja zaawansowana",
        "Simple setup" => "Prosta konfiguracja",
        "IMAP" => "IMAP",
        "POP3" => "POP3",
        "TLS" => "TLS",
        "STARTTLS" => "STARTTLS",
        "Use the usual sending server" => "Domyślny serwer wysyłania",
        "Incoming security" => "Szyfrowanie połączenia przy odbiorze",
        "Sending user name" => "Nazwa użytkownika przy wysyłaniu",
        "Check your email address and try again." => "Sprawdź adres e-mail i spróbuj ponownie.",
        "That password didn’t work" => "To hasło nie zadziałało",
        "glassmail couldn’t find your mail server. Ask your provider for its settings, or use Advanced setup." => {
            "glassmail nie znalazł serwera poczty. Poproś dostawcę poczty o ustawienia albo otwórz konfigurację zaawansowaną."
        }
        "glassmail couldn’t connect to your mail server. Try again in a moment." => {
            "glassmail nie połączył się z serwerem poczty. Spróbuj za chwilę."
        }
        "To use Proton Mail with glassmail, set up Proton Mail Bridge first, then use Advanced setup." => {
            "Aby używać poczty Proton Mail w glassmail, skonfiguruj najpierw Proton Mail Bridge, a potem otwórz konfigurację zaawansowaną."
        }
        "Get Proton Mail Bridge" => "Pobierz Proton Mail Bridge",
        "Turn on 2-Step Verification in your Google account, then create an app password for glassmail." => {
            "Włącz weryfikację dwuetapową na koncie Google, a potem utwórz hasło do aplikacji glassmail."
        }
        "Open Sign-In and Security in your Apple Account and create an app-specific password." => {
            "Na koncie Apple otwórz „Logowanie i zabezpieczenia” i utwórz hasło do aplikacji."
        }
        "Open Account Security in Yahoo and choose Create app password." => {
            "Otwórz ustawienia bezpieczeństwa konta Yahoo i wybierz opcję utworzenia hasła do aplikacji."
        }
        "Paste that password here and try again." => "Wklej tutaj to hasło i spróbuj ponownie.",
        "If Microsoft offers app passwords for your account, turn on two-step verification, create an app password and paste it here." => {
            "Jeśli twoje konto Microsoft pozwala tworzyć hasła do aplikacji, włącz weryfikację dwuetapową, utwórz hasło i wklej je tutaj."
        }
        "If that fails, your account may require Microsoft sign-in, which glassmail can’t use yet." => {
            "Jeśli to nie pomoże, twoje konto może wymagać logowania przez Microsoft, którego glassmail jeszcze nie obsługuje."
        }
        "Open password settings" => "Otwórz ustawienia hasła",
        "Use {} from {}" => "Użyj konta {} z aplikacji {}",
        "Open mail saved on this device" => "Otwórz pocztę zapisaną na tym urządzeniu",
        "Your inbox is ready." => "Twoja skrzynka jest gotowa.",
        "Copying your old mail…" => "Kopiuję twoją starą pocztę…",
        "That account is already here." => "To konto jest już dodane.",
        "Change password" => "Zmień hasło",
        "New password" => "Nowe hasło",
        "Check new password" => "Sprawdź nowe hasło",
        "Remove account" => "Usuń konto",
        "Add another account" => "Dodaj kolejne konto",
        "Save to finish adding your account." => "Zapisz, żeby dodać konto.",
        "Save to use the new password." => "Zapisz, żeby zacząć używać nowego hasła.",
        "Like my device" => "Jak na urządzeniu",
        "Show advanced settings" => "Pokaż ustawienia zaawansowane",
        "Encrypt mail when I can" => "Szyfruj pocztę, gdy to możliwe",
        "Add an account to use encryption." => "Dodaj konto, żeby szyfrować pocztę.",
        // First run
        "POP3 and IMAP" => "POP3 i IMAP",
        "Your theme’s colours" => "Kolory twojego motywu",
        "Search everything" => "Szukaj we wszystkim",
        "Three short steps: your account, your old mail, and the look." => "Trzy krótkie kroki: konto, stara poczta i wygląd.",
        "Get started" => "Zaczynamy",
        "Your mail account" => "Twoje konto pocztowe",
        "Set up in {}: {}, POP over {}, password from your keyring" => "Skonfigurowane w {}: {}, POP przez {}, hasło z pęku kluczy",
        "No account was found in other mail apps. Add yours below." => "W innych programach pocztowych nie ma żadnego konta. Dodaj swoje poniżej.",
        "Use a different account" => "Użyj innego konta",
        "Only read an existing mail folder" => "Tylko czytaj istniejący folder poczty",
        "Back" => "Wstecz",
        "Continue" => "Dalej",
        "Try again" => "Spróbuj ponownie",
        "Step {} of {}" => "Krok {} z {}",
        "Gmail: pick IMAP below and use an app password (Google Account, Security, App passwords). " => {
            "Gmail: wybierz poniżej IMAP i użyj hasła do aplikacji (Konto Google, Bezpieczeństwo, Hasła do aplikacji). "
        }
        "Or forward your Gmail to another address and add that one here" => "Możesz też przekierować Gmaila na inny adres i dodać tutaj tamten",
        "POP3: download, then remove from the server after 14 days" => "POP3: pobiera, a po 14 dniach usuwa z serwera",
        "IMAP: keep mail in sync" => "IMAP: synchronizuje pocztę",
        "Read a mail folder" => "Czytaj folder poczty",
        "glassmail reads a Maildir folder another app fills, without fetching mail itself. Messages you open are marked read there too." => {
            "glassmail czyta folder Maildir, który zapełnia inny program, i sam nie pobiera poczty. Otwarte wiadomości są tam też oznaczane jako przeczytane."
        }
        "Bring your old mail" => "Przenieś starą pocztę",
        "There’s no old mail to copy." => "Nie ma starej poczty do skopiowania.",
        "Copy what other apps already downloaded. A message that’s there twice is copied once." => {
            "Skopiuj to, co inne programy już pobrały. Wiadomość, która jest w dwóch miejscach, zostanie skopiowana raz."
        }
        "No mail from other apps was found. New mail starts arriving after setup." => {
            "Nie ma poczty z innych programów. Nowa poczta zacznie przychodzić po konfiguracji."
        }
        "Stop Evolution from checking {}" => "Wyłącz sprawdzanie {} w Evolution",
        "Otherwise both apps download the same mail. You can turn it back on in Evolution." => {
            "Inaczej oba programy będą pobierać tę samą pocztę. Możesz to włączyć z powrotem w Evolution."
        }
        "Your theme’s colours, light or dark as it is" => "Kolory twojego motywu, jasne albo ciemne jak on",
        "Light or dark, as your desktop is" => "Jasny albo ciemny, jak twój pulpit",
        "Pick a look" => "Wybierz wygląd",
        "Always light, in the same colours" => "Zawsze jasny, w tych samych kolorach",
        "Always dark, in the same colours" => "Zawsze ciemny, w tych samych kolorach",
        "Dinner on Friday?" => "Kolacja w piątek?",
        "Are we still on for Friday? I booked the table for seven." => "Piątek dalej aktualny? Zarezerwowałam stolik na siódmą.",
        "Yesterday" => "Wczoraj",
        "Your prints are ready" => "Twoje odbitki są gotowe",
        "Twelve prints on matte paper, ready for pickup." => "Dwanaście odbitek na matowym papierze czeka na odbiór.",
        "Finish setup" => "Zakończ konfigurację",
        "Setting up" => "Konfiguracja",
        "Copying your mail. This takes a moment the first time." => "Kopiuję pocztę. Za pierwszym razem to chwilę trwa.",
        "Saving your settings…" => "Zapisuję ustawienia…",
        "All set" => "Gotowe",
        "{} copied.{}" => "Skopiowano: {}.{}",
        " {} skipped because they were already there." => " Pominięto: {}, bo już tam były.",
        "glassmail reads {}." => "glassmail czyta {}.",
        "Setup didn’t finish" => "Konfiguracja się nie udała",
        "Open my inbox" => "Otwórz skrzynkę",
        // The tour
        "Your folders" => "Twoje foldery",
        "The number next to a folder is its unread mail. New mail is checked every few minutes; click the time at the bottom to check now." => {
            "Liczba obok folderu to nieprzeczytana poczta. Nowa poczta jest sprawdzana co kilka minut; kliknij godzinę na dole, żeby sprawdzić teraz."
        }
        "Press " => "Naciśnij ",
        " and type. The start of a word is enough and accents don’t matter: “zolw” finds “żółw”. " => {
            " i pisz. Wystarczy początek słowa, a polskie znaki nie są potrzebne: „zolw” znajdzie „żółw”. "
        }
        " clears it." => " czyści pole.",
        "Your mail" => "Twoja poczta",
        ", or the arrow keys, move through the list. Opening a message marks it read." => {
            " albo strzałki przesuwają po liście. Otwarcie wiadomości oznacza ją jako przeczytaną."
        }
        " marks a message unread and " => " oznacza wiadomość jako nieprzeczytaną, a ",
        " flags it. Pictures from the internet stay blocked until you allow them, so senders can’t see when you open their mail." => {
            " oznacza ją flagą. Obrazy z internetu są zablokowane, dopóki na nie nie pozwolisz, więc nadawcy nie widzą, kiedy otwierasz ich pocztę."
        }
        " writes a new message, " => " pisze nową wiadomość, ",
        " replies to all and " => " odpowiada wszystkim, a ",
        " forwards. What you write is kept in Drafts as you type, and Ctrl+Enter sends it. Drop files on the window to attach them." => {
            " przekazuje dalej. To, co piszesz, zapisuje się na bieżąco w Szkicach, a Ctrl+Enter to wysyła. Upuść pliki na okno, żeby je załączyć."
        }
        "That’s the tour" => "To cały przewodnik",
        " any time to see it again." => " w każdej chwili, żeby zobaczyć go jeszcze raz.",
        "Tour" => "Przewodnik",
        "{} of {}" => "{} z {}",
        "Skip" => "Pomiń",
        "Done" => "Gotowe",
        "Next" => "Dalej",
        // Encryption (OpenPGP)
        "Encryption" => "Szyfrowanie",
        "Encrypted" => "Zaszyfrowana",
        "Encrypt" => "Szyfruj",
        "Encrypted message" => "Zaszyfrowana wiadomość",
        "Encrypt and sign it with OpenPGP" => "Zaszyfruj i podpisz przez OpenPGP",
        "No key for {}" => "Brak klucza dla {}",
        "Only you and the people it was sent to can read this" => "Przeczytać ją możesz tylko ty i jej odbiorcy",
        "Signature checked" => "Podpis sprawdzony",
        "Signed with the key glassmail knows for this sender" => "Podpisana kluczem, który glassmail zna dla tego nadawcy",
        "Signature doesn’t match" => "Podpis się nie zgadza",
        "The message changed after it was signed, or someone else signed it" => "Wiadomość zmieniła się po podpisaniu albo podpisał ją ktoś inny",
        "Signed" => "Podpisana",
        "Signed, but the sender’s key isn’t known here yet, or uses an outdated method" => "Podpisana, ale klucza nadawcy tu jeszcze nie ma albo podpis używa przestarzałej metody",
        "This message is encrypted to a key that isn’t on this device. Import your key in Settings, Encryption." => {
            "Ta wiadomość jest zaszyfrowana kluczem, którego nie ma na tym urządzeniu. Zaimportuj swój klucz w Ustawieniach, w zakładce Szyfrowanie."
        }
        "With a key, glassmail signs and encrypts mail to people whose key it knows, and opens mail encrypted to you. It learns people's keys from their mail (Autocrypt) or from a file." => {
            "Z kluczem glassmail podpisuje i szyfruje pocztę do osób, których klucz zna, i otwiera pocztę zaszyfrowaną do ciebie. Klucze innych poznaje z ich poczty (Autocrypt) albo z pliku."
        }
        "Save an account first." => "Najpierw zapisz konto.",
        "No key yet" => "Brak klucza",
        "Make a key" => "Utwórz klucz",
        "Import a key" => "Zaimportuj klucz",
        "Save public key" => "Zapisz klucz publiczny",
        "Remove for good?" => "Usunąć na zawsze?",
        "Making a key…" => "Tworzę klucz…",
        "Your key is ready. Mail you send now tells people your key." => "Klucz gotowy. Poczta, którą teraz wyślesz, przekaże go odbiorcom.",
        "Key imported" => "Zaimportowano klucz",
        "Saved {}" => "Zapisano {}",
        "Key removed" => "Usunięto klucz",
        "Key added for {}" => "Dodano klucz dla {}",
        "Key forgotten" => "Zapomniano klucz",
        "Passphrase of the key for {}" => "Hasło klucza dla {}",
        "Empty if it has none" => "Puste, jeśli go nie ma",
        "Import" => "Importuj",
        "Other people's keys" => "Klucze innych osób",
        "None yet. They arrive with people's mail, or import one." => "Na razie żadnych. Przychodzą z pocztą od innych albo możesz zaimportować plik.",
        "from their mail" => "z ich poczty",
        "from a file" => "z pliku",
        "Forget" => "Zapomnij",
        "Import someone's key" => "Zaimportuj czyjś klucz",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polish_plurals() {
        POLISH.store(true, Ordering::Relaxed);
        assert_eq!(count(1, "message"), "1 wiadomość");
        assert_eq!(count(3, "result"), "3 wyniki");
        assert_eq!(count(12, "result"), "12 wyników");
        assert_eq!(count(22, "copy"), "22 kopie");
        assert_eq!(date("Mon 12 Oct 2026, 14:32"), "pon. 12 paź 2026, 14:32");
        assert_eq!(tf("Step {} of {}", &[&1, &3]), "Krok 1 z 3");
        POLISH.store(false, Ordering::Relaxed);
        assert_eq!(count(2, "message"), "2 messages");
    }
}
