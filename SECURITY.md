# Security

**Found a problem?** Please do not open a public issue. Use **Security → Report a vulnerability** in this repository. Only the owner sees it.

Say what happens, how to repeat it, and which version you use (Settings, at the bottom of the menu). Leave out real notes, passwords and keys.

Only the newest version gets fixes.

## How BedRock protects you

- Only `bedrock-cloud.exe` goes online. The app and the AI server do not.
- Sign-ins are encrypted by Windows for your user and are never stored with your notes.
- Sync can be encrypted with your own passphrase. Nobody can restore a lost passphrase.
- An update is compared with the SHA-256 that GitHub measured before it runs.
- AI tools only reach the folder you connect, never hidden folders, and every overwrite keeps an older copy.
- BedRock never runs files that came with a skill. The safety check of the Skills Hub finds known dangers, not all of them.

The programs are not signed yet. Download them only from https://bedrocknotes.pages.dev or the releases of this repository.
