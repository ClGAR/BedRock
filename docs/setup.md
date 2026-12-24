# Set up BedRock

Download `BedRock-Setup.exe` (7 MB) from https://bedrocknotes.pages.dev. It installs for one Windows user into `%LOCALAPPDATA%\Programs\BedRock`, adds the icons, and updates an older version. Remove it in Windows Settings → Apps; notes and settings stay. The file is not signed, so Windows may show "Windows protected your PC".

A new user sees the welcome page first: notes folder, theme and Start. `Ctrl+K` → "Show Welcome Page" shows it again.
The BedRock icon opens Home: quick actions, recent notes, bookmarks and activity.

Built it yourself? The program is `target\release\bedrock.exe`. Keep `bedrock-cloud.exe` and `bedrock-mcp.exe` in the same folder.

## 1. Sync with GitHub (about 10 minutes)
1. Make a new, empty, **private** repository on github.com, for example `notes`. Do not use a repository that already holds something else.
2. Settings → Sync → More options → Show → GitHub with a token → "Make a token". Choose "Only select repositories", your new repository, and Repository permissions → Contents: Read and write.
3. Paste the token into BedRock and press Sign in.
4. Settings → Sync: choose the account, type `your-name/notes`, switch on "Encrypt everything", choose a passphrase of at least 12 characters, press Turn on sync.
5. Press "Sync now". The first sync of a large vault takes a while, because GitHub allows about 80 writes a minute.

Write the passphrase down somewhere safe. Without it, nobody can read the encrypted copy.
On the second computer: same steps, same repository, same passphrase, an empty vault folder.
Is the vault in OneDrive? Then do not let BedRock and OneDrive both sync it between the same two computers.

## 2. Sign in with GitHub
BedRock is registered on GitHub as "BedRock Notes" (github.com/apps/bedrock-notes), and its Client ID is built in. It is not a secret.
1. Settings → Sync → Sign in with GitHub. The browser opens; paste the code, it is already copied.
2. Make a private, empty repository on GitHub.
3. Settings → Sync shows step 2. "Allow a repository" opens GitHub: choose only that repository. "Check again" then finds it by itself. Press Turn on sync.
4. For a website: switch on Pages in the settings of its repository once. The app may do that itself only with "Administration", which may also delete repositories.

## 3. Google Drive (optional)
1. console.cloud.google.com: new project, enable "Google Drive API".
2. Google Auth Platform: fill in the branding, audience "External", then "Publish app" (In production). Otherwise the sign-in ends after 7 days.
3. Clients → Create → "Desktop app". Copy Client ID and secret into Settings → Sync → More options → Google ID. They are kept encrypted, so "Sign in with Google" opens the browser at once from then on.

BedRock only sees files that it made itself.

## 4. A website from your notes
1. Add the property `publish: true` to a note, or add a folder in Settings → Advanced → Website.
2. Press "Show the notes" and read the list. Only these become public.
3. Make a second, **public** repository for the website (GitHub Pages is free only for public ones). The token also needs Pages: Read and write and Administration: Read and write for it.
4. Fill in account and repository, press "Publish…".

Other properties: `permalink`, `title`, `description`, `image`, `password`. Own style: `publish.css` in the vault.
A page with a `password` carries its pictures and files inside the locked text, up to 30 MB. Take a long password: anybody can download the page and try short ones.
"Save as a folder" makes the same website for Cloudflare Pages, Vercel or your own server.

## 5. Skills Hub
1. Click the brain below Home on the left, or a goal in "Skills for your AI" on Home. `Ctrl+K` and "Skills Hub" works too.
2. Pick a category or search, press "Preview & Audit", read the safety check, press "Download to Brain". It goes to `skills/<category>/<skill>/` in the vault.
3. "Installed" → "Export to Agent…" copies a skill to Claude Code, Antigravity or `~/.agents/skills` (Codex and Antigravity). BedRock shows the folder and asks first.
4. "+ Add GitHub Repo URL" adds any public repository. "Refresh list" looks for new skills.

The safety check finds known dangers, not all of them. BedRock never runs files of a skill.
Without a GitHub account GitHub allows 60 requests an hour, so a refresh reads 40 sources at once.

## 6. Short view for AI
AI tools get at most 200 lines of a long note by themselves (`ai_max_lines` in the note changes that) and can ask for single sections or the full text. The note is never changed.

1. To always give the full text of a note, add the property `ai_compact: false` to it.
2. Settings → Advanced → "Short view for AI" adds a switch and a preview to a note's `⋮` menu.

An AI can overwrite a note only after it read the text that is in it now. Older versions stay in "Version history" in the `⋮` menu.

## 7. Connect your AI (21 tools)
1. Settings → Connect your AI → Connect, next to Claude Code, Codex or Antigravity.
2. BedRock shows which file changes and asks. Press "Yes, connect".
3. Start the AI tool again, or open a new chat in it.
4. Copy the first question from the same page and ask it.

"Disconnect" removes only BedRock's entry. For Antigravity the old file is kept as `mcp_config.json.before-bedrock`.
Another vault: open it in BedRock and press "Use this vault".

By hand, for Claude Code:

```powershell
claude mcp add --scope user bedrock -- "$env:LOCALAPPDATA\Programs\BedRock\bedrock-mcp.exe" "C:\path\to\your\notes"
```

Antigravity, in `mcpServers` of `mcp_config.json` in the folder `.gemini\config` of your user folder:

```json
"bedrock": {
  "command": "C:\\Users\\YOU\\AppData\\Local\\Programs\\BedRock\\bedrock-mcp.exe",
  "args": ["C:\\path\\to\\your\\notes"]
}
```

Settings → Connect your AI can make it read-only and hide folders.

## Without the window
`bedrock-cloud sync --vault <folder>` (add `--watch 300` to keep going) and `bedrock-cloud publish --vault <folder> --deploy github-pages`. Every line of the output is JSON. For a scheduled task on this computer, as the same Windows user.

## Where things are
- Sign-ins: `%APPDATA%\BedRock\accounts.bin`, encrypted by Windows for this user
- Sync settings, log and note usage: `%LOCALAPPDATA%\BedRock\cloud\`
- Nothing of this is in the vault

## 8. Categories
1. The four-boxes icon above the file list sorts all notes: Projects, Planning, Decisions, Skills, Knowledge, Daily notes, Other. No file is moved.
2. A note's category comes from its property `category` or `type`, then its folder, then its name. `+` adds your own, like `Recipes: cooking, food`.
3. The list icon keeps an index note per category in the folder `Categories`. New vaults start with this on.
4. The sort icon (Tidy up) shows which notes could move into the folder of their category. It moves only what is ticked, and can undo it.

## 9. Updates
A BedRock that was installed with the setup file asks GitHub 10 seconds after its start, and then every 6 hours, for the newest release of `ClGAR/BedRock`. If there is one, **Update** appears at the top. One click downloads the setup file, compares it with the SHA-256 that GitHub measured, installs it and opens BedRock again.

Settings → Advanced → "Look for updates" turns the question off.

## Automatic backup and crash file

Once a day, when a file changed, BedRock copies the notes to `%LOCALAPPDATA%\BedRock\backups`. It keeps the last 7 backups and one for each of the 3 months before. Files that did not change are shared between the backups, so they take their space once (a USB drive with FAT or exFAT cannot share, there every backup is a full copy). Settings → Notes & folders → "Automatic backup" chooses a folder on another drive or turns it off. A backup is a normal folder: open it as a vault, or copy notes out of it. Do not write in a backup, because a shared file belongs to several of them. On this computer, backups of more than 2 GB are not made.

If BedRock closes by itself, `%LOCALAPPDATA%\BedRock\crash.txt` says when and where in the program. Quoted text is left out, because it could be from a note, and the file is never sent anywhere. Settings → Advanced → "Crash file" shows it.
