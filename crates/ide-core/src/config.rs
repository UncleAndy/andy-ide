//! Application configuration stored in `~/.config/andy-ide/config.toml`.
//!
//! Unknown keys are preserved: the file is read into a struct with a flattened
//! remainder, so a newer version of the editor can add settings without an older
//! one dropping them on save.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use toml::Value;

use crate::fs::write_atomic;

/// Colour scheme of the interface and of syntax highlighting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

/// Colour scheme of the editor alone. `Auto` follows the interface's Dark/Light choice; every
/// other variant is fixed and does not move when the interface theme or palette changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditorTheme {
    #[default]
    Auto,
    Dark,
    Light,
    Monokai,
    Dracula,
    OneDark,
    SolarizedDark,
    SolarizedLight,
    GithubDark,
    Borland,
    Cobalt,
    Cobalt2,
    NightOwl,
    TokyoNight,
    Nord,
}

impl EditorTheme {
    pub const ALL: [EditorTheme; 15] = [
        EditorTheme::Auto,
        EditorTheme::Dark,
        EditorTheme::Light,
        EditorTheme::Monokai,
        EditorTheme::Dracula,
        EditorTheme::OneDark,
        EditorTheme::SolarizedDark,
        EditorTheme::SolarizedLight,
        EditorTheme::GithubDark,
        EditorTheme::Borland,
        EditorTheme::Cobalt,
        EditorTheme::Cobalt2,
        EditorTheme::NightOwl,
        EditorTheme::TokyoNight,
        EditorTheme::Nord,
    ];

    pub fn title(self) -> &'static str {
        match self {
            EditorTheme::Auto => "Auto (follow interface)",
            EditorTheme::Dark => "Dark",
            EditorTheme::Light => "Light",
            EditorTheme::Monokai => "Monokai",
            EditorTheme::Dracula => "Dracula",
            EditorTheme::OneDark => "One Dark",
            EditorTheme::SolarizedDark => "Solarized Dark",
            EditorTheme::SolarizedLight => "Solarized Light",
            EditorTheme::GithubDark => "GitHub Dark",
            EditorTheme::Borland => "Borland",
            EditorTheme::Cobalt => "Cobalt",
            EditorTheme::Cobalt2 => "Cobalt2",
            EditorTheme::NightOwl => "Night Owl",
            EditorTheme::TokyoNight => "Tokyo Night",
            EditorTheme::Nord => "Nord",
        }
    }

    fn is_default(&self) -> bool {
        *self == EditorTheme::Auto
    }
}

/// The colour scheme of the Files manager, separate from the window and editor schemes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilesTheme {
    #[default]
    Auto,
    Mc,
    McDark,
}

impl FilesTheme {
    pub const ALL: [FilesTheme; 3] = [FilesTheme::Auto, FilesTheme::Mc, FilesTheme::McDark];

    pub fn title(self) -> &'static str {
        match self {
            FilesTheme::Auto => "Auto (follow interface)",
            FilesTheme::Mc => "MC",
            FilesTheme::McDark => "MC Dark",
        }
    }

    fn is_default(&self) -> bool {
        *self == FilesTheme::Auto
    }
}

/// How marked Files rows stand out beyond their colours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilesMarkStyle {
    Color,
    #[default]
    Bold,
    Underline,
    Inverse,
    BoldUnderline,
}

impl FilesMarkStyle {
    pub const ALL: [FilesMarkStyle; 5] = [
        FilesMarkStyle::Color,
        FilesMarkStyle::Bold,
        FilesMarkStyle::Underline,
        FilesMarkStyle::Inverse,
        FilesMarkStyle::BoldUnderline,
    ];

    pub fn title(self) -> &'static str {
        match self {
            FilesMarkStyle::Color => "Color only",
            FilesMarkStyle::Bold => "Bold",
            FilesMarkStyle::Underline => "Underline",
            FilesMarkStyle::Inverse => "Inverse",
            FilesMarkStyle::BoldUnderline => "Bold + underline",
        }
    }

    fn is_default(&self) -> bool {
        *self == FilesMarkStyle::Bold
    }
}

/// Monospace family used by the editor independently of the interface's monospace font.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditorFont {
    #[default]
    Hack,
    JetBrainsMono,
    GeistMono,
}

impl EditorFont {
    pub const ALL: [EditorFont; 3] = [
        EditorFont::Hack,
        EditorFont::JetBrainsMono,
        EditorFont::GeistMono,
    ];

    pub fn title(self) -> &'static str {
        match self {
            EditorFont::Hack => "Hack",
            EditorFont::JetBrainsMono => "JetBrains Mono",
            EditorFont::GeistMono => "Geist Mono",
        }
    }

    fn is_default(&self) -> bool {
        *self == EditorFont::Hack
    }
}

/// Bounds of the editor's own font size, in logical points, and its default.
pub const EDITOR_FONT_SIZE_MIN: f32 = 8.0;
pub const EDITOR_FONT_SIZE_MAX: f32 = 32.0;
pub const DEFAULT_EDITOR_FONT_SIZE: f32 = 13.0;

/// A named colour palette on top of the light/dark mode. `Agent` is the
/// blue-grey palette drawn from the agent-panel mockup; the others come from
/// shadcn's own colour themes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePalette {
    #[default]
    Agent,
    Neutral,
    Zinc,
    Stone,
    Blue,
    Green,
    Rose,
    Violet,
}

impl ThemePalette {
    pub const ALL: [ThemePalette; 8] = [
        ThemePalette::Agent,
        ThemePalette::Neutral,
        ThemePalette::Zinc,
        ThemePalette::Stone,
        ThemePalette::Blue,
        ThemePalette::Green,
        ThemePalette::Rose,
        ThemePalette::Violet,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ThemePalette::Agent => "Agent",
            ThemePalette::Neutral => "Neutral",
            ThemePalette::Zinc => "Zinc",
            ThemePalette::Stone => "Stone",
            ThemePalette::Blue => "Blue",
            ThemePalette::Green => "Green",
            ThemePalette::Rose => "Rose",
            ThemePalette::Violet => "Violet",
        }
    }

    fn is_default(&self) -> bool {
        *self == ThemePalette::Agent
    }
}

/// User settings.
///
/// `default` at the container level makes every missing key fall back to
/// [`Config::default`], so a file may set only what it needs.
/// A language server as a person wrote it down: the name the registry uses, and the command and
/// arguments that replace the ones built into the window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSetting {
    /// The server's name in the registry: `rust-analyzer`, `pyright`, `gopls`, `clangd`.
    pub name: String,
    /// The program to run; empty keeps the built-in one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Its arguments; empty keeps the built-in ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

/// The least and most a tab strip may be asked to take, in points.
pub const TABS_HEIGHT_MIN: u8 = 13;
pub const TABS_HEIGHT_MAX: u8 = 24;
/// The height of the tab strip when the settings say nothing: egui_stack's own.
pub const DEFAULT_TABS_HEIGHT: u8 = 24;
/// The least and most a panel's top band may be asked to take, in points.
pub const HEADER_HEIGHT_MIN: u8 = 13;
pub const HEADER_HEIGHT_MAX: u8 = 64;
/// The height of a panel's top band when the settings say nothing.
pub const DEFAULT_HEADER_HEIGHT: u8 = 24;
/// The least and most the inner tab block may be asked to take, in points.
pub const INNER_TABS_HEIGHT_MIN: u8 = 13;
pub const INNER_TABS_HEIGHT_MAX: u8 = 64;
/// The height of the inner tabs block when the settings say nothing.
pub const DEFAULT_INNER_TABS_HEIGHT: u8 = 24;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    #[serde(default, skip_serializing_if = "ThemePalette::is_default")]
    pub palette: ThemePalette,
    pub font_size: f32,
    /// The editor's own colour scheme; independent of `theme` and `palette` unless `Auto`.
    #[serde(default, skip_serializing_if = "EditorTheme::is_default")]
    pub editor_theme: EditorTheme,
    /// The Files manager's own colour scheme; independent of the window and editor unless `Auto`.
    #[serde(default, skip_serializing_if = "FilesTheme::is_default")]
    pub files_theme: FilesTheme,
    /// The Files manager's own monospace family.
    #[serde(default, skip_serializing_if = "EditorFont::is_default")]
    pub files_font: EditorFont,
    /// How marked Files rows stand out beyond colour.
    #[serde(default, skip_serializing_if = "FilesMarkStyle::is_default")]
    pub files_mark_style: FilesMarkStyle,
    /// The Files manager's separator colour; `None` follows the selected theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_line_color: Option<[u8; 3]>,
    /// The editor's own monospace family.
    #[serde(default, skip_serializing_if = "EditorFont::is_default")]
    pub editor_font: EditorFont,
    /// The editor's own font size, in logical points.
    pub editor_font_size: f32,
    /// How wide one indent step is, in columns; also how wide a tab is drawn.
    pub tab_width: u8,
    /// Height of the strip of panel tabs, in points.
    pub tabs_height: u8,
    /// The height of every panel's top information/action band, in points.
    pub header_height: u8,
    /// The height of the Editor and Terminal inner tabs block, in points.
    pub inner_tabs_height: u8,
    /// Whether an indent step is written with spaces; a tab otherwise.
    pub indent_with_spaces: bool,
    pub show_hidden: bool,
    /// Take the trailing whitespace off every line when a file is saved.
    pub trim_trailing_whitespace: bool,
    /// Save every file that has edits this often, in seconds; zero is never.
    pub autosave_seconds: u32,
    /// The program the terminal runs; empty means `$SHELL`.
    pub terminal_shell: String,
    /// How many lines the terminal keeps behind the screen.
    pub scrollback: usize,
    /// Whether a finished turn or a waiting agent is announced by the desktop.
    pub notifications: bool,
    /// Whether a language server that dies is brought back on its own.
    pub auto_reconnect: bool,
    /// Language servers whose commands a person has replaced, by name.
    pub servers: Vec<ServerSetting>,
    /// Open the window maximized, as it was when it was last closed.
    pub window_maximized: bool,
    /// The project a launch opens when it names none and no recent project is free.
    ///
    /// `None` means the window's own under the home, `<home>/andy-ide/projects/default`.
    pub default_project: Option<PathBuf>,
    /// Keys this version does not know about, kept verbatim.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            palette: ThemePalette::Agent,
            font_size: 14.0,
            editor_theme: EditorTheme::Auto,
            files_theme: FilesTheme::Auto,
            files_font: EditorFont::Hack,
            files_mark_style: FilesMarkStyle::Bold,
            files_line_color: None,
            editor_font: EditorFont::Hack,
            editor_font_size: DEFAULT_EDITOR_FONT_SIZE,
            tab_width: 4,
            tabs_height: DEFAULT_TABS_HEIGHT,
            header_height: DEFAULT_HEADER_HEIGHT,
            inner_tabs_height: DEFAULT_INNER_TABS_HEIGHT,
            indent_with_spaces: true,
            show_hidden: false,
            trim_trailing_whitespace: false,
            autosave_seconds: 0,
            terminal_shell: String::new(),
            scrollback: 2000,
            notifications: true,
            auto_reconnect: true,
            servers: Vec::new(),
            window_maximized: false,
            default_project: None,
            extra: BTreeMap::new(),
        }
    }
}

impl Config {
    /// Reads the configuration; a missing or unreadable file gives the defaults.
    pub fn load_or_default(path: &Path) -> Config {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Config::default();
        };
        match toml::from_str::<Config>(&text) {
            Ok(mut config) => {
                config.tabs_height = config.tabs_height.clamp(TABS_HEIGHT_MIN, TABS_HEIGHT_MAX);
                config.header_height = config
                    .header_height
                    .clamp(HEADER_HEIGHT_MIN, HEADER_HEIGHT_MAX);
                config.inner_tabs_height = config
                    .inner_tabs_height
                    .clamp(INNER_TABS_HEIGHT_MIN, INNER_TABS_HEIGHT_MAX);
                config.editor_font_size = config
                    .editor_font_size
                    .clamp(EDITOR_FONT_SIZE_MIN, EDITOR_FONT_SIZE_MAX);
                config
            }
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "configuration is unreadable, using defaults"
                );
                Config::default()
            }
        }
    }

    /// Writes the configuration atomically, creating the parent directory.
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)?;
        write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_heights_have_defaults_and_are_clamped_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = Config::default();
        assert_eq!(config.header_height, DEFAULT_HEADER_HEIGHT);
        assert_eq!(config.inner_tabs_height, DEFAULT_INNER_TABS_HEIGHT);

        std::fs::write(&path, "header_height = 2\ninner_tabs_height = 200\n").unwrap();
        let loaded = Config::load_or_default(&path);
        assert_eq!(loaded.header_height, HEADER_HEIGHT_MIN);
        assert_eq!(loaded.inner_tabs_height, INNER_TABS_HEIGHT_MAX);

        let changed = Config {
            header_height: 37,
            inner_tabs_height: 44,
            ..Config::default()
        };
        changed.save(&path).unwrap();
        let again = Config::load_or_default(&path);
        assert_eq!(again.header_height, 37);
        assert_eq!(again.inner_tabs_height, 44);
    }
}

#[cfg(test)]
mod editor_settings_tests {
    use super::*;

    #[test]
    fn the_editor_settings_default_to_auto_hack_and_13_points() {
        let config = Config::default();
        assert_eq!(config.editor_theme, EditorTheme::Auto);
        assert_eq!(config.files_theme, FilesTheme::Auto);
        assert_eq!(config.files_font, EditorFont::Hack);
        assert_eq!(config.files_mark_style, FilesMarkStyle::Bold);
        assert_eq!(config.editor_font, EditorFont::Hack);
        assert_eq!(config.editor_font_size, DEFAULT_EDITOR_FONT_SIZE);
        assert_eq!(EditorTheme::ALL.len(), 15);
        assert_eq!(FilesTheme::ALL.len(), 3);
        assert_eq!(FilesMarkStyle::ALL.len(), 5);
        assert_eq!(EditorFont::ALL.len(), 3);
    }

    #[test]
    fn the_editor_settings_are_clamped_and_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "editor_theme = \"Monokai\"\neditor_font = \"JetBrainsMono\"\neditor_font_size = 2.0\n",
        )
        .unwrap();
        let loaded = Config::load_or_default(&path);
        assert_eq!(loaded.editor_theme, EditorTheme::Monokai);
        assert_eq!(loaded.editor_font, EditorFont::JetBrainsMono);
        assert_eq!(loaded.editor_font_size, EDITOR_FONT_SIZE_MIN);

        let changed = Config {
            editor_theme: EditorTheme::SolarizedLight,
            editor_font: EditorFont::GeistMono,
            editor_font_size: 18.5,
            ..Config::default()
        };
        changed.save(&path).unwrap();
        let again = Config::load_or_default(&path);
        assert_eq!(again.editor_theme, EditorTheme::SolarizedLight);
        assert_eq!(again.editor_font, EditorFont::GeistMono);
        assert_eq!(again.editor_font_size, 18.5);
    }
}

#[cfg(test)]
mod files_theme_tests {
    use super::*;

    #[test]
    fn the_files_theme_is_saved_independently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let changed = Config {
            files_theme: FilesTheme::McDark,
            ..Config::default()
        };
        changed.save(&path).unwrap();
        let again = Config::load_or_default(&path);
        assert_eq!(again.files_theme, FilesTheme::McDark);
        assert_eq!(again.editor_theme, EditorTheme::Auto);

        let changed = Config {
            files_font: EditorFont::GeistMono,
            files_mark_style: FilesMarkStyle::Inverse,
            files_line_color: Some([255, 255, 255]),
            ..Config::default()
        };
        changed.save(&path).unwrap();
        let again = Config::load_or_default(&path);
        assert_eq!(again.files_font, EditorFont::GeistMono);
        assert_eq!(again.files_mark_style, FilesMarkStyle::Inverse);
        assert_eq!(again.files_line_color, Some([255, 255, 255]));
        assert_eq!(again.editor_font, EditorFont::Hack);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("files_theme = \"Auto\""));
        assert!(written.contains("files_mark_style = \"Inverse\""));
    }
}
