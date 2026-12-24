//! Voice recordings: the microphone goes into a WAV file in `attachments` and the open note gets
//! a player for it. Uses the sound functions of Windows, loaded when they are first needed.

use std::path::{Path, PathBuf};
use std::time::Instant;

use iced::widget::{button, container, row, text};
use iced::{Alignment, Element, Length, Task};

use super::icons::{self, IconKind};
use super::theme::{self, PaletteTokens};
use super::{App, Message, ViewMode, blocks, file_menu, folders, platform};
use crate::vault_config;

/// Enough for speech, and small: about 2 MB a minute.
const RATE: u32 = 16_000;
const SOUNDS: [&str; 5] = ["wav", "mp3", "m4a", "ogg", "flac"];

#[derive(Debug, Clone)]
pub enum Event {
    /// Starts a recording, or ends it and puts it into the note.
    Toggle,
    /// Plays a recording of the vault, or stops it.
    Play(String),
}

#[derive(Default)]
pub struct Recorder {
    since: Option<Instant>,
    /// The note the recording belongs to.
    note: Option<PathBuf>,
    /// Name of the file that is heard now.
    playing: Option<String>,
}

impl Recorder {
    /// Whether something is recorded or played now.
    pub fn is_running(&self) -> bool {
        self.since.is_some() || self.playing.is_some()
    }
}

/// Runs a command of the Windows sound system and returns its answer.
fn command(line: &str) -> Result<String, String> {
    platform::sound_command(line)
}

/// The name in a line that shows a sound: `![[Recording.wav]]`.
pub fn sound(line: &str) -> Option<&str> {
    let inside = line.trim().strip_prefix("![[")?.strip_suffix("]]")?;
    let target = inside.split('|').next().unwrap_or(inside).trim();
    let is_sound = Path::new(target).extension().is_some_and(|extension| SOUNDS.iter().any(|known| extension.eq_ignore_ascii_case(known)));
    (is_sound && !inside.contains("]]")).then_some(target)
}

/// The file of that name, in the vault only.
fn find(app: &App, name: &str) -> Option<PathBuf> {
    let place: PathBuf = app.vault_root.join(name).components().collect();
    let is_listed = |path: &Path| app.assets.iter().any(|(asset, _)| asset == path);
    if is_listed(&place) {
        return Some(place);
    }
    let by_name = |asset: &&PathBuf| asset.file_name().is_some_and(|file| file.to_string_lossy().eq_ignore_ascii_case(name));
    app.assets.iter().map(|(asset, _)| asset).find(by_name).cloned()
}

fn start(app: &mut App) -> Result<(), String> {
    let _ = command("close bedrock_mic");
    command("open new type waveaudio alias bedrock_mic")?;
    let bytes = RATE * 2;
    let format = format!("set bedrock_mic time format ms bitspersample 16 channels 1 samplespersec {RATE} bytespersec {bytes} alignment 2");
    let started = command(&format).and_then(|_| command("record bedrock_mic"));
    if let Err(problem) = started {
        let _ = command("close bedrock_mic");
        return Err(format!("The microphone could not be used: {problem}"));
    }
    app.extra.recorder.since = Some(Instant::now());
    app.extra.recorder.note = app.selected_note.clone().filter(|_| app.mode == ViewMode::Note);
    app.status = "Recording. Click the red time below to stop".to_string();
    Ok(())
}

/// Ends the recording and returns its file in the vault.
fn finish(root: &Path) -> Result<PathBuf, String> {
    command("stop bedrock_mic")?;
    // Windows wants a short path without surprises, so the file moves to the vault afterwards.
    let draft = std::env::temp_dir().join(format!("bedrock-recording-{}.wav", std::process::id()));
    let _ = std::fs::remove_file(&draft);
    command(&format!("save bedrock_mic \"{}\" wait", draft.display()))?;
    let folder = root.join("attachments");
    let file = folder.join(format!("Recording {}.wav", crate::templates::time_name()));
    std::fs::create_dir_all(&folder).and_then(|()| std::fs::copy(&draft, &file)).map_err(|err| format!("{err}. The recording is still in {}", draft.display()))?;
    let _ = std::fs::remove_file(&draft);
    let _ = command("close bedrock_mic");
    Ok(file)
}

/// Adds the player at the end of the note, or makes a note for it.
fn attach(app: &mut App, file: &Path) -> Result<(), String> {
    super::flush_all_pending_saves(app);
    folders::rescan(app);
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let note = app.extra.recorder.note.take().filter(|note| note.is_file());
    let is_open = note.is_some() && note == app.selected_note;
    match note {
        Some(note) if !is_open => super::open_note_in_tab(app, note, true),
        Some(_) => {}
        None => {
            let folder = vault_config::clean_folder(&app.vault_config.new_note_folder).unwrap_or_default();
            let folder: PathBuf = app.vault_root.join(folder).components().collect();
            folders::create_note(app, &folder, name.trim_end_matches(".wav"))?;
        }
    }
    app.mode = ViewMode::Note;
    app.last_content_mode = ViewMode::Note;
    app.editing_block = None;
    let before = app.editor.text();
    let text = format!("{}\n\n![[{name}]]\n", before.trim_end());
    let text = crate::vault::keep_line_endings(&before, text.trim_start());
    app.history.push(before);
    app.editor = super::NoteText::new(text.as_str());
    app.blocks = blocks::parse_blocks(&text);
    super::mark_dirty(app);
    super::flush_all_pending_saves(app);
    file_menu::refresh(app);
    app.status = format!("Saved {name}");
    Ok(())
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let result = match event {
        Event::Toggle if app.extra.recorder.since.is_none() => start(app),
        Event::Toggle => match finish(&app.vault_root) {
            Ok(file) => {
                app.extra.recorder.since = None;
                attach(app, &file)
            }
            // It goes on, so nothing is lost and a second try is possible.
            Err(problem) => Err(format!("The recording could not be saved: {problem}")),
        },
        Event::Play(name) => {
            let _ = command("close bedrock_player");
            if app.extra.recorder.playing.take().as_ref() == Some(&name) {
                return Task::none();
            }
            let Some(file) = find(app, &name) else {
                app.status = format!("File not found: {name}");
                return Task::none();
            };
            let opened = command(&format!("open \"{}\" alias bedrock_player", file.display()));
            if opened.and_then(|_| command("play bedrock_player")).is_err() {
                let _ = command("close bedrock_player");
                // Windows knows a program for it.
                return Task::done(Message::OpenExternalAsset(file));
            }
            app.extra.recorder.playing = Some(name);
            Ok(())
        }
    };
    if let Err(problem) = result {
        app.status = problem;
    }
    Task::none()
}

/// Notices the end of what is played.
pub fn poll(app: &mut App) {
    if app.extra.recorder.playing.is_some() && command("status bedrock_player mode").as_deref() != Ok("playing") {
        let _ = command("close bedrock_player");
        app.extra.recorder.playing = None;
    }
}

/// Before the app closes: what was said is kept.
pub fn close(app: &mut App) {
    if app.extra.recorder.since.is_some() {
        let _ = update(app, Event::Toggle);
    }
}

fn send(event: Event) -> Message {
    Message::Recorder(event)
}

/// The running time in the bar at the bottom. A click stops the recording.
pub fn status<'a>(app: &App, p: PaletteTokens) -> Option<Element<'a, Message>> {
    let secs = app.extra.recorder.since?.elapsed().as_secs();
    let label = text(format!("● {}:{:02} Stop recording", secs / 60, secs % 60)).size(11).color(p.danger);
    Some(button(label).padding([2, 6]).style(theme::ghost_button).on_press(send(Event::Toggle)).into())
}

/// The player in a note.
pub fn view<'a>(name: &str, playing: Option<&str>, p: PaletteTokens) -> Element<'a, Message> {
    let is_playing = playing == Some(name);
    let (icon, label) = if is_playing { (IconKind::Stop, "Stop") } else { (IconKind::Play, "Play") };
    let short = name.rsplit('/').next().unwrap_or(name).to_string();
    let content = row![
        icons::icon(icon, 15.0, p.accent),
        text(label).size(13).color(p.text_primary),
        text(short).size(12).color(p.text_muted).width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let player = button(content).width(Length::Fill).padding([9, 12]).style(theme::ghost_button).on_press(send(Event::Play(name.to_string())));
    container(player).width(Length::Fill).style(theme::callout_container).into()
}

pub fn is_on(app: &App) -> bool {
    app.extra.recorder.since.is_some()
}

/// Name of the file that is heard now.
pub fn playing(app: &App) -> Option<&str> {
    app.extra.recorder.playing.as_deref()
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    #[test]
    fn a_recording_gets_a_player_in_its_note() {
        assert_eq!(sound("![[a/b.WAV|x]]"), Some("a/b.WAV"));
        for other in ["![[a.md]]", "![[a.png]]", "[[a.wav]]", "![[a.wav]] ![[b.wav]]"] {
            assert_eq!(sound(other), None, "{other}");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let note = root.join("N.md");
        std::fs::write(&note, "text\r\n").expect("note");
        std::fs::create_dir(root.join("attachments")).expect("folder");
        let file = root.join("attachments").join("Recording 1.wav");
        std::fs::write(&file, "x").expect("sound");
        let mut app = test_app("");
        app.vault_root = root.clone();
        app.notes = vec![note.clone()];
        let _ = super::super::update(&mut app, Message::SelectNote(note.clone()));
        app.extra.recorder.note = Some(note.clone());
        attach(&mut app, &file).expect("attached");
        assert_eq!(std::fs::read_to_string(&note).expect("read"), "text\r\n\r\n![[Recording 1.wav]]\r\n");
        assert_eq!(find(&app, "Recording 1.wav"), Some(file.clone()));
        assert_eq!(find(&app, "../Recording 1.wav"), None);
        let _ = super::super::view(&app);
        // Without an open note it gets its own.
        attach(&mut app, &file).expect("attached");
        assert!(root.join("Recording 1.md").is_file());
    }

    #[test]
    #[cfg(windows)]
    fn windows_knows_the_sound_commands() {
        assert!(command("play nothing_with_this_name").is_err());
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("silence.wav");
        let size = 3200_u32;
        let mut wave = b"RIFF".to_vec();
        wave.extend((36 + size).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        for (number, bytes) in [(16, 4), (1, 2), (1, 2), (RATE, 4), (RATE * 2, 4), (2, 2), (16, 2)] {
            wave.extend(&number.to_le_bytes()[..bytes]);
        }
        wave.extend(b"data");
        wave.extend(size.to_le_bytes());
        wave.resize(wave.len() + size as usize, 0);
        std::fs::write(&file, wave).expect("write");
        command(&format!("open \"{}\" alias bedrock_test", file.display())).expect("open");
        assert_eq!(command("set bedrock_test time format ms").and_then(|_| command("status bedrock_test length")).as_deref(), Ok("100"));
        command("close bedrock_test").expect("close");
    }
}
