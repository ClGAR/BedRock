# BedRock

A note app for Windows that anyone can use. Write it down once, and your AI remembers it too.

**[Download for Windows](https://bedrocknotes.pages.dev)** · 9 MB · free · no account

![BedRock's home page: 70 example notes drawn as a brain of small blocks](docs/home.webp)

Your notes are plain Markdown files in a folder on your computer. Any other editor can open them, also without BedRock.

## What it does

- **Write:** type `/` for headings, lists, tables and pictures, and `[[` to link notes.
- **Find:** one search box for names, text and commands, and a 3D map of all notes.
- **Plan:** boards, tasks, a note for each day, and tables made from many notes.
- **Your AI:** Claude Code, Codex and Antigravity can read and write the same notes. You choose what they may see, and every change can be undone.
- **Keep safe:** older versions, deleted notes that come back, backups, and sync through your own private GitHub repository, encrypted if you want.

How everything is set up: [docs/setup.md](docs/setup.md)

## Install

1. Download `BedRock-Setup.exe` from the [website](https://bedrocknotes.pages.dev).
2. Open it. BedRock is not signed yet, so Windows may show a blue warning: **More info**, then **Run anyway**.
3. Pick a folder for your notes and press **Start**.

It needs Windows 10 or 11 with 64 bits. Remove it in Windows Settings → Apps. Your notes stay.

## What goes over the internet

BedRock has no tracking and no server of its own. The app itself never goes online. A second program, `bedrock-cloud.exe`, does that for these jobs:

- **Updates:** an installed BedRock asks GitHub if there is a newer version. Settings → Advanced → "Look for updates" turns this off.
- **Sync, website and Skills Hub:** only when you use them.

An AI tool that you connect sends what it reads to its own maker. Hide folders from it in Settings → Connect your AI.

Sign-ins are encrypted by Windows and never stored with your notes.

## Build it yourself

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
| `crates/bedrock-setup` | The setup file |
| `vendor` | Two parts of [iced](https://github.com/iced-rs/iced), changed for BedRock |

## Help and security

Something is broken, or you have an idea? [Open an issue](https://github.com/ClGAR/BedRock/issues). Please leave out private notes and keys.
Found a security problem? See [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE): use it, change it and share it, also for money. Keep the license text with it.

BedRock is not made by or connected with Obsidian, Anthropic, OpenAI, Google or GitHub. The libraries it uses are listed in [THIRD-PARTY.txt](THIRD-PARTY.txt).
