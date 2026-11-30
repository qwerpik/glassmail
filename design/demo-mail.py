#!/usr/bin/env python3
"""Writes a made-up mailbox for screenshots: two accounts, conversations,
HTML mail, attachments, flags. Nothing here is anyone's real mail.

    design/demo-mail.py OUT_DIR [en|pl]

OUT_DIR gets `config/config.toml` and `data/mail`, `data/mail-work`; run
glassmail with GLASSMAIL_CONFIG_DIR=OUT_DIR/config GLASSMAIL_DATA_DIR=OUT_DIR/data.
The addresses use example.org domains and hosts that don't exist, so the
app never fetches or sends anything.
"""

import base64
import email.utils
import os
import sys
import time

OUT = sys.argv[1]
LANG = sys.argv[2] if len(sys.argv) > 2 else "en"
NOW = time.time()
COUNTER = [0]

ME = ("Maja Nowak", "maja@studio.example.org")
WORK = ("Maja Nowak", "maja.nowak@lumen.example.org")

PIXEL_PNG = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
)


def T(en, pl):
    return pl if LANG == "pl" else en


def ts(hours_ago):
    return NOW - hours_ago * 3600


def msgid(n):
    return f"<demo-{n}@example.org>"


def write(store, folder, flags, headers, body, hours_ago, attachments=()):
    COUNTER[0] += 1
    n = COUNTER[0]
    root = os.path.join(OUT, "data", store)
    folder_dir = root if folder == "Inbox" else os.path.join(root, "." + folder)
    for sub in ("cur", "new", "tmp"):
        os.makedirs(os.path.join(folder_dir, sub), exist_ok=True)
    when = ts(hours_ago)
    lines = [f"Date: {email.utils.formatdate(when, localtime=True)}"]
    lines += [f"{k}: {v}" for k, v in headers.items()]
    lines.append("MIME-Version: 1.0")
    html = body.lstrip().startswith("<")
    if attachments or html:
        boundary = f"demo-{n}"
        lines.append(f'Content-Type: multipart/mixed; boundary="{boundary}"')
        parts = []
        if html:
            parts.append(f"--{boundary}\nContent-Type: text/html; charset=utf-8\nContent-Transfer-Encoding: 8bit\n\n{body}\n")
        else:
            parts.append(f"--{boundary}\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: 8bit\n\n{body}\n")
        for name, kind, data in attachments:
            encoded = base64.encodebytes(data).decode()
            parts.append(
                f"--{boundary}\nContent-Type: {kind}; name=\"{name}\"\nContent-Disposition: attachment; filename=\"{name}\"\n"
                f"Content-Transfer-Encoding: base64\n\n{encoded}"
            )
        text = "\n".join(lines) + "\n\n" + "".join(parts) + f"--{boundary}--\n"
    else:
        lines.append("Content-Type: text/plain; charset=utf-8")
        lines.append("Content-Transfer-Encoding: 8bit")
        text = "\n".join(lines) + "\n\n" + body + "\n"
    name = f"{int(when)}.{n:04d}_demo.example:2,{flags}"
    path = os.path.join(folder_dir, "cur", name)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    os.utime(path, (when, when))
    return msgid(n)


def addr(person):
    return email.utils.formataddr(person)


def mail(store, me, folder, flags, sender, subject, body, hours_ago, reply_to=None, attachments=(), to=None):
    n = COUNTER[0] + 1
    headers = {
        "From": addr(sender),
        "To": addr(to or me),
        "Subject": subject,
        "Message-ID": msgid(n),
    }
    if reply_to:
        headers["In-Reply-To"] = reply_to
        headers["References"] = reply_to
    return write(store, folder, flags, headers, body, hours_ago, attachments)


def newsletter(title, lead, button):
    return f"""<html><body style="margin:0;background:#f4f1ec;font-family:Helvetica,Arial,sans-serif">
<table width="100%" cellpadding="0" cellspacing="0"><tr><td align="center" style="padding:32px 16px">
<table width="560" cellpadding="0" cellspacing="0" style="background:#ffffff;border-radius:16px">
<tr><td style="padding:32px 36px 8px;font-size:13px;letter-spacing:2px;color:#a0522d">LUMEN STUDIO</td></tr>
<tr><td style="padding:0 36px;font-size:28px;font-weight:bold;color:#1d1b16">{title}</td></tr>
<tr><td style="padding:16px 36px;font-size:16px;line-height:1.6;color:#4a463f">{lead}</td></tr>
<tr><td style="padding:8px 36px 36px"><a href="https://example.org" style="background:#1d1b16;color:#fff;padding:12px 22px;border-radius:24px;text-decoration:none;font-size:15px">{button}</a></td></tr>
</table></td></tr></table></body></html>"""


def main():
    # Personal account
    s = "mail"
    anna = ("Anna Kowalska", "anna@kowalska.example.org")
    tom = ("Tom Becker", "tom@becker.example.org")
    lena = ("Lena Ortiz", "lena@ortiz.example.org")
    bike = ("Velo Repairs", "hello@velo.example.org")
    rail = ("Rail Tickets", "no-reply@rail.example.org")
    first = mail(s, ME, "Inbox", "S", anna, T("Dinner on Friday?", "Kolacja w piątek?"),
                 T("Are we still on for Friday? I booked the table for seven at the little place by the river.\n\nAnna",
                   "Piątek dalej aktualny? Zarezerwowałam stolik na siódmą w tej małej knajpce nad rzeką.\n\nAnna"), 30)
    mine = mail(s, ME, "Sent", "S", ME, T("Re: Dinner on Friday?", "Re: Kolacja w piątek?"),
                T("Yes! Seven is perfect. I'll bring the photos from the trip.\n\nMaja",
                  "Tak! Siódma pasuje. Przyniosę zdjęcia z wyjazdu.\n\nMaja"), 28, reply_to=first, to=anna)
    mail(s, ME, "Inbox", "", anna, T("Re: Dinner on Friday?", "Re: Kolacja w piątek?"),
         T("Great, see you there. Tom is coming too, he says hi.", "Super, do zobaczenia. Tomek też będzie, pozdrawia."), 2, reply_to=mine)
    mail(s, ME, "Inbox", "", tom, T("Photos from the lake", "Zdjęcia znad jeziora"),
         T("Here are the best ones. The sunset one came out really well.\n\nTom",
           "Tu są najlepsze. To z zachodem słońca wyszło świetnie.\n\nTomek"), 1,
         attachments=[("lake-sunset.jpg", "image/png", PIXEL_PNG * 40), ("boat.jpg", "image/png", PIXEL_PNG * 30)])
    mail(s, ME, "Inbox", "SF", lena, T("Your flat keys", "Klucze do mieszkania"),
         T("I left the spare keys with the neighbour on the second floor. Water the plants on Tuesday if you can!",
           "Zostawiłam zapasowe klucze u sąsiadki z drugiego piętra. Podlej kwiaty we wtorek, jeśli dasz radę!"), 6)
    mail(s, ME, "Inbox", "", bike, T("Your bike is ready", "Rower gotowy do odbioru"),
         T("New chain and brake pads are on. Pick it up any day before 6 pm.", "Nowy łańcuch i klocki hamulcowe założone. Można odebrać codziennie do 18."), 4)
    mail(s, ME, "Inbox", "S", rail, T("Your ticket to Kraków", "Twój bilet do Krakowa"),
         T("Saturday 08:12, carriage 7, seat 45. Have a good trip.", "Sobota 08:12, wagon 7, miejsce 45. Dobrej podróży."), 50,
         attachments=[("ticket.pdf", "application/pdf", b"%PDF-1.4\n% demo\n")])
    for i, (who, subj, text) in enumerate([
        (("Kasia Wiśniewska", "kasia@example.org"), T("Book club: next pick", "Klub książki: następna lektura"), T("I vote for something short this time.", "Głosuję za czymś krótszym tym razem.")),
        (("Marek Zieliński", "marek@example.org"), T("Climbing on Sunday", "Wspinaczka w niedzielę"), T("Gym opens at 10, I can drive.", "Ścianka otwiera się o 10, mogę podwieźć.")),
        (("Garden Club", "news@garden.example.org"), T("Tomato seedlings swap", "Wymiana sadzonek pomidorów"), T("Bring what you have, take what you need.", "Przynieś, co masz, weź, czego potrzebujesz.")),
    ]):
        mail(s, ME, "Inbox", "S", who, subj, text, 70 + i * 20)
    mail(s, ME, "Drafts", "DS", ME, T("Thank-you note", "Podziękowanie"), T("Thank you for the lovely evening,", "Dziękuję za cudowny wieczór,"), 3, to=lena)
    mail(s, ME, "Junk", "", ("Prize Desk", "win@prizes.example.org"), T("You won a cruise!!!", "Wygrałeś rejs!!!"), T("Click to claim.", "Kliknij, żeby odebrać."), 12)

    # Work account
    w = "mail-work"
    ola = ("Ola Lewandowska", "ola@lumen.example.org")
    piotr = ("Piotr Dąbrowski", "piotr@lumen.example.org")
    studio = ("Lumen Studio", "news@lumen.example.org")
    brief = mail(w, WORK, "Inbox", "S", ola, T("Brief: autumn campaign", "Brief: kampania jesienna"),
                 T("Attached is the brief. Can we look at first sketches on Thursday?", "W załączniku brief. Możemy obejrzeć pierwsze szkice w czwartek?"), 26,
                 attachments=[("autumn-brief.pdf", "application/pdf", b"%PDF-1.4\n% demo brief\n")])
    mail(w, WORK, "Inbox", "", piotr, T("Re: Brief: autumn campaign", "Re: Brief: kampania jesienna"),
         T("Thursday works for me. I'll book the small room.", "Czwartek mi pasuje. Zarezerwuję małą salę."), 0.5, reply_to=brief)
    mail(w, WORK, "Inbox", "F", ola, T("Print proofs are in", "Próbne wydruki już są"),
         T("The paper looks great, colours are a touch warm. Come have a look.", "Papier wygląda świetnie, kolory lekko za ciepłe. Wpadnij zobaczyć."), 5)
    mail(w, WORK, "Inbox", "", studio, T("Studio news: the new print room", "Wieści ze studia: nowa drukarnia"),
         newsletter(T("The new print room is open", "Nowa drukarnia już działa"),
                    T("Twelve prints on matte paper, ready the same day. Come by for coffee and a tour on Friday.",
                      "Dwanaście odbitek na matowym papierze, gotowe tego samego dnia. Wpadnij w piątek na kawę i oprowadzanie."),
                    T("Book a slot", "Zarezerwuj termin")), 8)

    os.makedirs(os.path.join(OUT, "config"), exist_ok=True)
    with open(os.path.join(OUT, "config", "config.toml"), "w", encoding="utf-8") as f:
        f.write(f"""[[accounts]]
protocol = "imap"
address = "{ME[1]}"
name = "{ME[0]}"
host = "imap.invalid"
port = 993
security = "tls"
username = "{ME[1]}"
store = "mail"
check_minutes = 60

[[accounts]]
protocol = "imap"
address = "{WORK[1]}"
name = "{WORK[0]}"
host = "imap.invalid"
port = 993
security = "tls"
username = "{WORK[1]}"
store = "mail-work"
check_minutes = 60

[look]
theme = "desktop"
language = "{LANG}"
""")
    print(f"{COUNTER[0]} demo messages in {OUT}")


main()
