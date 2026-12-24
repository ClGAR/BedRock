<img src="docs/banner.webp" width="100%" alt="BedRock: a block of bedrock standing in the ground">

<div align="center">

**The note app for people who are new to AI.**<br>
Write it down once, and your AI remembers it too.

### [Download for Windows](https://bedrocknotes.pages.dev)

7 MB · free · no account · 100% Rust

</div>

<a href="docs/home.webp"><img src="docs/cover.webp" width="100%" alt="BedRock's home page: 645 made-up notes drawn as a brain of small blocks. Click to see it whole."></a>

<img src="docs/ground-1.webp" width="100%" alt="">

<img align="left" width="56%" src="docs/note.webp" alt="A note with tasks and a tip">

### Write it down

Type `/` for lists, tables and pictures.

Your notes are plain Markdown files in a folder on your PC. Any editor can open them.

<br clear="all"><br>

<img src="docs/ground-2.webp" width="100%" alt="">

<img align="right" width="56%" src="docs/connect.webp" alt="The page Connect your AI with a Connect button for each tool">

### Connect your AI

Press **Connect** next to Claude Code, Codex or Antigravity. No keys, no config files.

You stay in charge: hide folders, make it read-only, and undo what it changed.

<br clear="all"><br>

<img src="docs/ground-3.webp" width="100%" alt="">

<img align="left" width="56%" src="docs/skills.webp" alt="The Skills Hub with goals such as Design a website or an app">

### Teach your AI

Pick a goal and get the skills for it: a website, an Excel table, a game.

There are 3,219 to choose from.

<br clear="all"><br>

<img src="docs/ground-4.webp" width="100%" alt="">

<img align="right" width="56%" src="docs/board.webp" alt="A board with the columns To do, Doing and Done">

### Plan it

Any note with tasks can be a board.

Give a task a priority, and move it along when it is done.

<br clear="all"><br>

<img src="docs/ground-5.webp" width="100%" alt="">

## Coming from Obsidian?

Open the same folder in BedRock. Your notes, links and tags work, and nothing is converted. BedRock is written 100% in Rust, with no web browser hidden inside, so it stays small and fast.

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
2. A blue window may come up. Press **More info**, then **Run anyway** ([why?](#why-the-blue-window)).
3. Pick a folder for your notes and press **Start**.

<img src="docs/warning-1.webp" width="49%" alt="Step 1: in the blue window &quot;Windows protected your PC&quot;, press More info"> <img src="docs/warning-2.webp" width="49%" alt="Step 2: press Run anyway">

If your browser stops the download first, open its download list and choose **Keep**.

You need Windows 10 or 11 (64-bit). To remove it: Windows Settings → Apps. Your notes stay.

Next: [connect your AI, sync and more](docs/setup.md)

### Why the blue window?

Windows shows it for new apps that few people have installed and that have no paid signature. BedRock is new and free, so it has none yet. It does not mean that Windows found something bad.

You do not have to take our word for it:

- **Read the code.** All of it is here.
- **Check the file.** This shows its SHA-256. It must be the same as on the [release page](https://github.com/ClGAR/BedRock/releases/latest):

  ```powershell
  Get-FileHash "$HOME\Downloads\BedRock-Setup.exe"
  ```

- **Build it yourself.** The steps are at the end of this page.

Only press **Run anyway** if you got the file from this page or from [bedrocknotes.pages.dev](https://bedrocknotes.pages.dev).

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
