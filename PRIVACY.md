# Privacy policy

glassmail is a mail app that runs on your own device. This policy covers the glassmail apps for Android, Windows and Linux. Last updated 30 November 2026.

## What glassmail collects

Nothing. glassmail has no account of its own, no analytics, no crash reporting and no advertising. The people who make glassmail never receive your mail, your contacts, your passwords or any information about how you use the app.

## What stays on your device

- **Your mail.** glassmail downloads your messages from the mail servers you add (over POP3 or IMAP) and keeps them in a folder on your device. It sends mail through the sending server (SMTP) of your account.
- **Your password.** It is kept in the system's password store: the keyring on Linux, Credential Manager on Windows, and on Android an encrypted file whose key lives in the Android Keystore. It is only ever sent to your own mail servers to log in.
- **Your settings.** They are kept in a settings file on your device.
- **Encryption keys.** Your OpenPGP key stays on your device, locked with a passphrase that is kept in the system's password store. Other people's public keys, learnt from their mail or imported, are kept next to your mail. Only the public half of your key is ever sent, inside the mail you send.
- **Addresses you write to.** Suggestions in the To, Cc and Bcc fields come from the mail already on your device.

## Connections glassmail makes

- To the incoming and sending servers of the accounts you add, encrypted with TLS.
- To websites only when you choose to: when you open a link, or when you allow pictures from the internet in a message. Pictures from the internet are blocked by default, because loading them can tell the sender that you opened their mail.

glassmail makes no other connections.

## Permissions on Android

- **Internet:** to fetch and send your mail.
- **Notifications:** to tell you about new mail. You can turn this off in Android's settings.
- **Files:** only the files you pick yourself to attach, through the system file picker.

## Deleting your data

Removing an account in Settings stops glassmail from using it. On Android, uninstalling glassmail deletes its mail folder, settings and stored passwords. On Linux and Windows, delete the glassmail folders listed in the README and the glassmail entries in the system password store. Mail that is still on your mail server stays there; glassmail does not control it.

## Children

glassmail is a general mail app and is not directed at children.

## Contact

Questions about this policy: open an issue at https://github.com/qwerpik/glassmail.
