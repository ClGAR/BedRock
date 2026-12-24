//! Look and behavior settings stored next to the older ones in `prefs.txt`.

use std::path::PathBuf;

use super::graph_view::GraphStyle;
use super::space::{Motion, NoteShape};

pub const ZOOM_STEPS: [u16; 7] = [80, 90, 100, 110, 125, 150, 175];
pub const MAX_BACKGROUND_DIM: u8 = 95;

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Accent color, `None` for the theme's own.
    pub accent: Option<[u8; 3]>,
    /// Installed font for notes, empty for the Sans/Mono/Serif choice.
    pub note_font: String,
    pub graph_style: GraphStyle,
    pub graph_folder_colors: bool,
    pub graph_motion: Motion,
    pub note_shape: NoteShape,
    pub background: Option<PathBuf>,
    /// How much of the background picture is covered, in percent.
    pub background_dim: u8,
    pub zoom: u16,
    /// Waits in a tab behind the dashboard at the next start.
    pub last_note: Option<PathBuf>,
    pub show_status_bar: bool,
    pub line_numbers: bool,
    pub smart_lists: bool,
    pub auto_pair: bool,
    pub open_in_source: bool,
    pub update_links: bool,
    pub recycle_bin: bool,
    pub show_covers: bool,
    pub spelling: bool,
    /// Shows the first steps for new users on Home.
    pub show_guide: bool,
    /// Shows the entries for the short view of notes for AI tools.
    pub ai_compact_tools: bool,
    /// Vim keys in source mode.
    pub vim_keys: bool,
    /// Open notes side by side with their names on the edge.
    pub stacked_tabs: bool,
    /// Asks now and then whether there is a newer BedRock.
    pub check_updates: bool,
    /// Copies the notes once a day.
    pub auto_backup: bool,
    /// Where the automatic backups go, `None` for the folder of the app on this computer.
    pub backup_folder: Option<PathBuf>,
}

/// An on/off setting of [`Options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    GraphFolderColors,
    StatusBar,
    LineNumbers,
    SmartLists,
    AutoPair,
    OpenInSource,
    UpdateLinks,
    RecycleBin,
    Covers,
    Spelling,
    AiCompact,
    Guide,
    VimKeys,
    StackedTabs,
    CheckUpdates,
    AutoBackup,
}

const FLAGS: [(Flag, &str); 16] = [
    (Flag::GraphFolderColors, "graph_folder_colors"),
    (Flag::StatusBar, "show_status_bar"),
    (Flag::LineNumbers, "line_numbers"),
    (Flag::SmartLists, "smart_lists"),
    (Flag::AutoPair, "auto_pair"),
    (Flag::OpenInSource, "open_in_source"),
    (Flag::UpdateLinks, "update_links"),
    (Flag::RecycleBin, "recycle_bin"),
    (Flag::Covers, "show_covers"),
    (Flag::Spelling, "spelling"),
    (Flag::AiCompact, "ai_compact_tools"),
    (Flag::Guide, "show_guide"),
    (Flag::VimKeys, "vim_keys"),
    (Flag::StackedTabs, "stacked_tabs"),
    (Flag::CheckUpdates, "check_updates"),
    (Flag::AutoBackup, "auto_backup"),
];

impl Default for Options {
    fn default() -> Self {
        Self {
            accent: None,
            note_font: String::new(),
            graph_style: GraphStyle::BrainMap,
            graph_folder_colors: true,
            graph_motion: Motion::Full,
            note_shape: NoteShape::Cube,
            background: None,
            background_dim: 80,
            zoom: 100,
            last_note: None,
            show_status_bar: true,
            line_numbers: false,
            smart_lists: true,
            auto_pair: true,
            open_in_source: false,
            update_links: true,
            recycle_bin: true,
            show_covers: true,
            spelling: true,
            ai_compact_tools: false,
            show_guide: false,
            vim_keys: false,
            stacked_tabs: false,
            check_updates: true,
            auto_backup: true,
            backup_folder: None,
        }
    }
}

/// `#7C3AED` or `7c3aed` as RGB.
pub fn parse_hex(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

pub fn to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

impl Options {
    pub fn flag(&mut self, flag: Flag) -> &mut bool {
        match flag {
            Flag::GraphFolderColors => &mut self.graph_folder_colors,
            Flag::StatusBar => &mut self.show_status_bar,
            Flag::LineNumbers => &mut self.line_numbers,
            Flag::SmartLists => &mut self.smart_lists,
            Flag::AutoPair => &mut self.auto_pair,
            Flag::OpenInSource => &mut self.open_in_source,
            Flag::UpdateLinks => &mut self.update_links,
            Flag::RecycleBin => &mut self.recycle_bin,
            Flag::Covers => &mut self.show_covers,
            Flag::Spelling => &mut self.spelling,
            Flag::AiCompact => &mut self.ai_compact_tools,
            Flag::Guide => &mut self.show_guide,
            Flag::VimKeys => &mut self.vim_keys,
            Flag::StackedTabs => &mut self.stacked_tabs,
            Flag::CheckUpdates => &mut self.check_updates,
            Flag::AutoBackup => &mut self.auto_backup,
        }
    }

    /// Reads one `key=value` pair. Unknown keys and bad values are ignored.
    pub fn read(&mut self, key: &str, value: &str) {
        match key {
            "accent" => self.accent = parse_hex(value),
            "note_font" => self.note_font = value.to_string(),
            "graph_motion" => self.graph_motion = Motion::from_id(value),
            "note_shape" => self.note_shape = NoteShape::from_id(value),
            "home_graph" => self.graph_style = GraphStyle::from_id(value),
            "background" => self.background = (!value.is_empty()).then(|| PathBuf::from(value)),
            "backup_folder" => self.backup_folder = (!value.is_empty()).then(|| PathBuf::from(value)),
            "last_note" => self.last_note = (!value.is_empty()).then(|| PathBuf::from(value)),
            "background_dim" => {
                if let Some(dim) = value.parse().ok().filter(|d| *d <= MAX_BACKGROUND_DIM) {
                    self.background_dim = dim;
                }
            }
            "zoom" => {
                if let Some(zoom) = value.parse().ok().filter(|z| ZOOM_STEPS.contains(z)) {
                    self.zoom = zoom;
                }
            }
            _ => {
                let flag = FLAGS.iter().find(|(_, name)| *name == key);
                if let (Some((flag, _)), Ok(on)) = (flag, value.parse()) {
                    *self.flag(*flag) = on;
                }
            }
        }
    }

    pub fn serialize(&self) -> String {
        let path = |path: &Option<PathBuf>| {
            path.as_deref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
        };
        let mut out = format!(
            "accent={}\nnote_font={}\nhome_graph={}\ngraph_motion={}\nnote_shape={}\nbackground={}\nbackground_dim={}\nzoom={}\nlast_note={}\nbackup_folder={}\n",
            self.accent.map(to_hex).unwrap_or_default(),
            self.note_font,
            self.graph_style.id(),
            self.graph_motion.id(),
            self.note_shape.id(),
            path(&self.background),
            self.background_dim,
            self.zoom,
            path(&self.last_note),
            path(&self.backup_folder),
        );
        let mut copy = self.clone();
        for (flag, name) in FLAGS {
            out.push_str(&format!("{name}={}\n", *copy.flag(flag)));
        }
        out
    }

    /// The next zoom step up or down.
    pub fn zoom_step(&self, delta: isize) -> u16 {
        let at = ZOOM_STEPS.iter().position(|z| *z == self.zoom).unwrap_or(2);
        let next = at.saturating_add_signed(delta).min(ZOOM_STEPS.len() - 1);
        ZOOM_STEPS[next]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Options {
        let mut options = Options::default();
        for (key, value) in raw.lines().filter_map(|line| line.split_once('=')) {
            options.read(key, value);
        }
        options
    }

    #[test]
    fn options_roundtrip() {
        let mut options = Options {
            accent: Some([0x7C, 0x3A, 0xED]),
            note_font: "Segoe UI".to_string(),
            graph_style: GraphStyle::Galaxy,
            graph_motion: Motion::Calm,
            note_shape: NoteShape::Heart,
            background: Some(PathBuf::from("C:/a b/p=1.jpg")),
            background_dim: 60,
            zoom: 125,
            last_note: Some(PathBuf::from("C:/v/A.md")),
            ..Options::default()
        };
        for (flag, _) in FLAGS {
            let on = options.flag(flag);
            *on = !*on;
        }
        assert_eq!(parse(&options.serialize()), options);
        assert_eq!(parse(&Options::default().serialize()), Options::default());
    }

    #[test]
    fn bad_values_keep_the_defaults() {
        let raw = "accent=#12\nzoom=33\nbackground_dim=99\nauto_pair=maybe\ngraph_style=x\nnope=1\n";
        assert_eq!(parse(raw), Options::default());
    }

    #[test]
    fn zoom_steps_stop_at_both_ends() {
        let at = |zoom, delta| Options { zoom, ..Options::default() }.zoom_step(delta);
        assert_eq!(at(100, 1), 110);
        assert_eq!(at(80, -1), 80);
        assert_eq!(at(175, 1), 175);
    }
}
