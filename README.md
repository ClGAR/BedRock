<div align="center">

<img src="assets/bedrock-icon.png" width="72" alt="">

# BedRock

**The note app for people who are new to AI.**<br>
Write it down once, and your AI remembers it too.

**[Download for Windows](https://bedrocknotes.pages.dev)**

7 MB · free · no account · 100% Rust

</div>

![BedRock's home page: 645 made-up notes drawn as a brain of small blocks, with skills, new notes and a calendar of the year](docs/home.webp)

## Why BedRock

AI tools forget you after every chat. BedRock gives them a memory: your own notes.

- **Easy to start.** Pick a folder and press Start. No plugins to find, no settings to learn first.
- **Your AI is built in.** Press **Connect** next to Claude Code, Codex or Antigravity. No keys, no config files.
- **You stay in charge.** Hide folders from the AI, make it read-only, and undo what it changed.
- **Your notes stay yours.** They are plain Markdown files in a folder on your PC. Any editor can open them.
- **Small and fast.** The app is written 100% in Rust. There is no web browser hidden inside.

## See it

<table>
<tr>
<td width="50%" valign="top"><img src="docs/note.webp" alt="A note with tasks and a tip"><br><b>Write.</b> Type <code>/</code> for lists, tables and pictures.</td>
<td width="50%" valign="top"><img src="docs/board.webp" alt="A board with the columns To do, Doing and Done"><br><b>Plan.</b> Any note with tasks can be a board.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/skills.webp" alt="The Skills Hub with goals such as Design a website or an app"><br><b>Teach your AI.</b> Pick a goal and get the skills for it.</td>
<td width="50%" valign="top"><img src="docs/connect.webp" alt="The page Connect your AI with a Connect button for each tool"><br><b>Connect it.</b> One button for each AI tool.</td>
</tr>
</table>

## Coming from Obsidian?

Open the same folder in BedRock. Your notes, links and tags work, and nothing is converted.

| | BedRock | Obsidian |
|---|---|---|
| Connect an AI to your notes | Built in, one button | With community plugins |
| Skills for your AI | 3,219 to choose from, checked for known dangers | Not built in |
| Space on disk¹ | 24 MB | 350 MB |
| Memory in use¹ | 20–23 MB | 186–212 MB |
| Sync | Free, through your own private GitHub or a shared folder | Paid service, or do it yourself |
| Source code | Open, MIT | Closed |
| Mac, Linux and phones | Not yet | Yes |
| Community plugins | No | Thousands |

¹ Measured on 23 December 2026 on one Windows 11 PC, with the same 69 notes in BedRock 0.1.0 and Obsidian 1.12.7.

Need your notes on a phone, or a special plugin? Then Obsidian is the better choice today.

## Install

1. Download `BedRock-Setup.exe` from the [website](https://bedrocknotes.pages.dev) and open it.
2. Windows may show a blue warning, because BedRock is not signed yet: **More info**, then **Run anyway**.
3. Pick a folder for your notes and press **Start**.

You need Windows 10 or 11 (64-bit). To remove it: Windows Settings → Apps. Your notes stay.

Next: [connect your AI, sync and more](docs/setup.md)

## Privacy

BedRock has no tracking and no server of its own. The app itself never goes online. A second program, `bedrock-cloud.exe`, does that for two jobs:

- **Updates:** it asks GitHub if there is a newer version. Turn it off in Settings → Advanced.
- **Sync, your website and skills:** only when you use them.

An AI tool that you connect sends what it reads to its own maker. Sign-ins are encrypted by Windows and never stored with your notes.

<details>
<summary><b>Build it yourself</b></summary>

<br>

You need [Rust](https://rustup.rs) 1.91 or newer and the C++ build tools of Visual Studio 2022.

```powershell
.\build-setup.cmd
```

This makes `target\release\BedRock-Setup.exe`. The tests run with `cargo test --workspace`.

| Folder | What is in it |
|---|---|
| `src` | The app: notes, search, graph, pages |
| `crates/bedrock-cloud` | Everything that uses the internet |
| `crates/bedrock-mcp` | The server that AI tools talk to |
| `crates/bedrock-light` | Draws the light of the graphs |
| `crates/bedrock-setup` | The setup file |
| `vendor` | Two parts of [iced](https://github.com/iced-rs/iced), changed for BedRock |

The only JavaScript and CSS here is for the web pages that BedRock can make from your notes.

</details>

## Help

- Something is broken, or you have an idea? [Open an issue](https://github.com/ClGAR/BedRock/issues). Please leave out private notes and keys.
- Found a security problem? See [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). The libraries it uses are listed in [THIRD-PARTY.txt](THIRD-PARTY.txt).

BedRock is not made by or connected with Obsidian, Anthropic, OpenAI, Google or GitHub.
