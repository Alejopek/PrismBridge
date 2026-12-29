# 4. Pairings are kept in the keyring, through secret-tool

Accepted, 2026-12-29.

A pairing's key lets its holder control the player it's for. It goes into the desktop's keyring by running `secret-tool`, fed through its standard input so that it never shows in a process list. The Secret Service libraries would add a D-Bus stack to the daemon for something that's read once at the start.

Without `secret-tool`, or with `no-keyring = true`, the keys go into `pairings.json` in the state folder, with mode `0600`. That's no worse than what an SSH key without a passphrase gets, and it's said in the log which of the two it is.

A keyring that's locked or doesn't answer is waited for. It is never taken for an empty one, since the next save would then wipe every pairing.
