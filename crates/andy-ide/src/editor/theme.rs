//! The editor's own colour schemes, independent of the window theme and palette.
//!
//! A palette covers everything the editor paints itself: the paper, the text and token colours,
//! gutter, selection, search, caret and the git margin marks. `Auto` follows the interface's
//! Dark/Light choice; every named scheme keeps its look whichever interface theme is active.

use egui::Color32;
use ide_core::{EditorTheme, Theme};
use ide_syntax::TokenKind;

/// Colours of the editor text area for one scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorPalette {
    pub background: Color32,
    pub foreground: Color32,
    pub selection: Color32,
    /// Behind a use of the symbol under the caret, dimmer than a selection.
    pub occurrence: Color32,
    /// Behind every match of the search in the bar.
    pub search: Color32,
    /// Behind the match the caret stands on.
    pub search_current: Color32,
    pub caret: Color32,
    pub gutter_bg: Color32,
    pub gutter_fg: Color32,
    pub gutter_fg_active: Color32,
    /// Behind the narrow marks column between the line numbers and the text:
    /// it has to stand off the gutter and the paper, so the start of the code
    /// and the room for a lightbulb are visible at a glance.
    pub marks_bg: Color32,
    /// The margin stripes: a line added, modified and deleted.
    pub mark_added: Color32,
    pub mark_modified: Color32,
    pub mark_deleted: Color32,
    pub keyword: Color32,
    pub type_: Color32,
    pub function: Color32,
    pub variable: Color32,
    pub constant: Color32,
    pub string: Color32,
    pub escape: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub doc_comment: Color32,
    pub attribute: Color32,
    pub operator: Color32,
    pub punctuation: Color32,
    pub error: Color32,
}

impl EditorPalette {
    /// Colour of one token in this scheme.
    pub fn token(self, kind: TokenKind) -> Color32 {
        match kind {
            TokenKind::Keyword => self.keyword,
            TokenKind::Type => self.type_,
            TokenKind::Function | TokenKind::Method => self.function,
            TokenKind::Variable => self.variable,
            TokenKind::Constant => self.constant,
            TokenKind::String => self.string,
            TokenKind::Escape => self.escape,
            TokenKind::Number => self.number,
            TokenKind::Comment => self.comment,
            TokenKind::DocComment => self.doc_comment,
            TokenKind::Attribute => self.attribute,
            TokenKind::Operator => self.operator,
            TokenKind::Punctuation => self.punctuation,
            TokenKind::Error => self.error,
        }
    }
}

const DARK_SEARCH: Color32 = Color32::from_rgba_premultiplied(120, 96, 24, 120);
const DARK_SEARCH_CURRENT: Color32 = Color32::from_rgba_premultiplied(196, 150, 30, 190);
const LIGHT_SEARCH: Color32 = Color32::from_rgba_premultiplied(255, 232, 150, 160);
const LIGHT_SEARCH_CURRENT: Color32 = Color32::from_rgba_premultiplied(255, 196, 60, 220);

pub const DARK: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x15, 0x1D, 0x2B),
    foreground: Color32::from_rgb(212, 212, 212),
    selection: Color32::from_rgb(38, 79, 120),
    occurrence: Color32::from_rgba_premultiplied(46, 74, 46, 90),
    search: DARK_SEARCH,
    search_current: DARK_SEARCH_CURRENT,
    caret: Color32::from_rgb(220, 220, 220),
    gutter_bg: Color32::from_rgb(30, 30, 30),
    gutter_fg: Color32::from_rgb(110, 110, 110),
    gutter_fg_active: Color32::from_rgb(200, 200, 200),
    marks_bg: Color32::from_rgb(40, 48, 63),
    mark_added: Color32::from_rgb(78, 154, 92),
    mark_modified: Color32::from_rgb(86, 132, 196),
    mark_deleted: Color32::from_rgb(196, 84, 84),
    keyword: Color32::from_rgb(197, 134, 192),
    type_: Color32::from_rgb(78, 201, 176),
    function: Color32::from_rgb(220, 220, 170),
    variable: Color32::from_rgb(156, 220, 254),
    constant: Color32::from_rgb(79, 193, 255),
    string: Color32::from_rgb(206, 145, 120),
    escape: Color32::from_rgb(215, 186, 125),
    number: Color32::from_rgb(181, 206, 168),
    comment: Color32::from_rgb(106, 153, 85),
    doc_comment: Color32::from_rgb(106, 153, 85),
    attribute: Color32::from_rgb(156, 220, 254),
    operator: Color32::from_rgb(212, 212, 212),
    punctuation: Color32::from_rgb(128, 128, 128),
    error: Color32::from_rgb(244, 71, 71),
};

pub const LIGHT: EditorPalette = EditorPalette {
    background: Color32::from_rgb(255, 255, 255),
    foreground: Color32::from_rgb(30, 30, 30),
    selection: Color32::from_rgb(181, 213, 255),
    occurrence: Color32::from_rgba_premultiplied(180, 214, 180, 120),
    search: LIGHT_SEARCH,
    search_current: LIGHT_SEARCH_CURRENT,
    caret: Color32::from_rgb(20, 20, 20),
    gutter_bg: Color32::from_rgb(242, 244, 247),
    gutter_fg: Color32::from_rgb(138, 145, 154),
    gutter_fg_active: Color32::from_rgb(40, 40, 40),
    marks_bg: Color32::from_rgb(226, 234, 246),
    mark_added: Color32::from_rgb(40, 130, 60),
    mark_modified: Color32::from_rgb(40, 90, 170),
    mark_deleted: Color32::from_rgb(180, 50, 50),
    keyword: Color32::from_rgb(160, 32, 160),
    type_: Color32::from_rgb(0, 110, 110),
    function: Color32::from_rgb(110, 80, 0),
    variable: Color32::from_rgb(20, 60, 140),
    constant: Color32::from_rgb(0, 90, 160),
    string: Color32::from_rgb(170, 60, 20),
    escape: Color32::from_rgb(140, 90, 0),
    number: Color32::from_rgb(60, 120, 20),
    comment: Color32::from_rgb(90, 130, 80),
    doc_comment: Color32::from_rgb(90, 130, 80),
    attribute: Color32::from_rgb(20, 60, 140),
    operator: Color32::from_rgb(30, 30, 30),
    punctuation: Color32::from_rgb(90, 90, 90),
    error: Color32::from_rgb(200, 30, 30),
};

/// Monokai — palette from VS Code's built-in theme-monokai (microsoft/vscode).
pub const MONOKAI: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x27, 0x28, 0x22),
    foreground: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    selection: Color32::from_rgba_premultiplied(68, 70, 73, 128),
    occurrence: Color32::from_rgba_premultiplied(23, 24, 20, 90),
    search: Color32::from_rgba_premultiplied(92, 88, 46, 102),
    search_current: Color32::from_rgba_premultiplied(138, 131, 70, 153),
    caret: Color32::from_rgb(0xF8, 0xF8, 0xF0),
    gutter_bg: Color32::from_rgb(0x27, 0x28, 0x22),
    gutter_fg: Color32::from_rgb(0x90, 0x90, 0x8A),
    gutter_fg_active: Color32::from_rgb(0xC2, 0xC2, 0xBF),
    marks_bg: Color32::from_rgb(53, 54, 46),
    mark_added: Color32::from_rgb(0xA6, 0xE2, 0x2E),
    mark_modified: Color32::from_rgb(0x66, 0xD9, 0xEF),
    mark_deleted: Color32::from_rgb(0xF9, 0x26, 0x72),
    keyword: Color32::from_rgb(0xF9, 0x26, 0x72),
    type_: Color32::from_rgb(0x66, 0xD9, 0xEF),
    function: Color32::from_rgb(0xA6, 0xE2, 0x2E),
    variable: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    constant: Color32::from_rgb(0xAE, 0x81, 0xFF),
    string: Color32::from_rgb(0xE6, 0xDB, 0x74),
    escape: Color32::from_rgb(0xAE, 0x81, 0xFF),
    number: Color32::from_rgb(0xAE, 0x81, 0xFF),
    comment: Color32::from_rgb(0x88, 0x84, 0x6F),
    doc_comment: Color32::from_rgb(0x88, 0x84, 0x6F),
    attribute: Color32::from_rgb(0xA6, 0xE2, 0x2E),
    operator: Color32::from_rgb(0xF9, 0x26, 0x72),
    punctuation: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    error: Color32::from_rgb(0xF4, 0x47, 0x47),
};

/// Dracula — palette and token rules from dracula/visual-studio-code (src/dracula.yml).
pub const DRACULA: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x28, 0x2A, 0x36),
    foreground: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    selection: Color32::from_rgb(0x44, 0x47, 0x5A),
    occurrence: Color32::from_rgb(0x42, 0x44, 0x50),
    search: Color32::from_rgba_premultiplied(102, 102, 102, 102),
    search_current: Color32::from_rgba_premultiplied(204, 147, 86, 204),
    caret: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    gutter_bg: Color32::from_rgb(0x28, 0x2A, 0x36),
    gutter_fg: Color32::from_rgb(0x62, 0x72, 0xA4),
    gutter_fg_active: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    marks_bg: Color32::from_rgb(58, 61, 80),
    mark_added: Color32::from_rgb(0x50, 0xFA, 0x7B),
    mark_modified: Color32::from_rgb(0x8B, 0xE9, 0xFD),
    mark_deleted: Color32::from_rgb(0xFF, 0x55, 0x55),
    keyword: Color32::from_rgb(0xFF, 0x79, 0xC6),
    type_: Color32::from_rgb(0x8B, 0xE9, 0xFD),
    function: Color32::from_rgb(0x50, 0xFA, 0x7B),
    variable: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    constant: Color32::from_rgb(0xBD, 0x93, 0xF9),
    string: Color32::from_rgb(0xF1, 0xFA, 0x8C),
    escape: Color32::from_rgb(0xFF, 0x79, 0xC6),
    number: Color32::from_rgb(0xBD, 0x93, 0xF9),
    comment: Color32::from_rgb(0x62, 0x72, 0xA4),
    doc_comment: Color32::from_rgb(0x62, 0x72, 0xA4),
    attribute: Color32::from_rgb(0x50, 0xFA, 0x7B),
    operator: Color32::from_rgb(0xFF, 0x79, 0xC6),
    punctuation: Color32::from_rgb(0xF8, 0xF8, 0xF2),
    error: Color32::from_rgb(0xFF, 0x55, 0x55),
};

/// One Dark — palette and syntax variables from atom/one-dark-syntax.
pub const ONE_DARK: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x28, 0x2C, 0x34),
    foreground: Color32::from_rgb(0xAB, 0xB2, 0xBF),
    selection: Color32::from_rgb(0x3E, 0x44, 0x51),
    occurrence: Color32::from_rgba_premultiplied(35, 38, 44, 90),
    search: Color32::from_rgba_premultiplied(20, 33, 61, 61),
    search_current: Color32::from_rgb(0x52, 0x8B, 0xFF),
    caret: Color32::from_rgb(0x52, 0x8B, 0xFF),
    gutter_bg: Color32::from_rgb(0x28, 0x2C, 0x34),
    gutter_fg: Color32::from_rgb(0x63, 0x6D, 0x83),
    gutter_fg_active: Color32::from_rgb(0xAB, 0xB2, 0xBF),
    marks_bg: Color32::from_rgb(54, 60, 72),
    mark_added: Color32::from_rgb(0x43, 0xD0, 0x8A),
    mark_modified: Color32::from_rgb(0xE0, 0xC2, 0x85),
    mark_deleted: Color32::from_rgb(0xE0, 0x52, 0x52),
    keyword: Color32::from_rgb(0xC6, 0x78, 0xDD),
    type_: Color32::from_rgb(0xE5, 0xC0, 0x7B),
    function: Color32::from_rgb(0x61, 0xAF, 0xEF),
    variable: Color32::from_rgb(0xE0, 0x6C, 0x75),
    constant: Color32::from_rgb(0xD1, 0x9A, 0x66),
    string: Color32::from_rgb(0x98, 0xC3, 0x79),
    escape: Color32::from_rgb(0x56, 0xB6, 0xC2),
    number: Color32::from_rgb(0xD1, 0x9A, 0x66),
    comment: Color32::from_rgb(0x5C, 0x63, 0x70),
    doc_comment: Color32::from_rgb(0x5C, 0x63, 0x70),
    attribute: Color32::from_rgb(0xD1, 0x9A, 0x66),
    operator: Color32::from_rgb(0xAB, 0xB2, 0xBF),
    punctuation: Color32::from_rgb(0xAB, 0xB2, 0xBF),
    error: Color32::from_rgb(0xE0, 0x6C, 0x75),
};

/// Solarized Dark — official Solarized palette and syntax mapping (altercation/solarized).
pub const SOLARIZED_DARK: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x00, 0x2B, 0x36),
    foreground: Color32::from_rgb(0x83, 0x94, 0x96),
    selection: Color32::from_rgb(0x07, 0x36, 0x42),
    occurrence: Color32::from_rgba_premultiplied(40, 80, 70, 100),
    search: DARK_SEARCH,
    search_current: DARK_SEARCH_CURRENT,
    caret: Color32::from_rgb(0x93, 0xA1, 0xA1),
    gutter_bg: Color32::from_rgb(0x07, 0x36, 0x42),
    gutter_fg: Color32::from_rgb(0x58, 0x6E, 0x75),
    gutter_fg_active: Color32::from_rgb(0x93, 0xA1, 0xA1),
    marks_bg: Color32::from_rgb(12, 69, 84),
    mark_added: Color32::from_rgb(0x85, 0x99, 0x00),
    mark_modified: Color32::from_rgb(0x26, 0x8B, 0xD2),
    mark_deleted: Color32::from_rgb(0xDC, 0x32, 0x2F),
    keyword: Color32::from_rgb(0x85, 0x99, 0x00),
    type_: Color32::from_rgb(0xB5, 0x89, 0x00),
    function: Color32::from_rgb(0x26, 0x8B, 0xD2),
    variable: Color32::from_rgb(0x26, 0x8B, 0xD2),
    constant: Color32::from_rgb(0xCB, 0x4B, 0x16),
    string: Color32::from_rgb(0x2A, 0xA1, 0x98),
    escape: Color32::from_rgb(0xCB, 0x4B, 0x16),
    number: Color32::from_rgb(0xD3, 0x36, 0x82),
    comment: Color32::from_rgb(0x58, 0x6E, 0x75),
    doc_comment: Color32::from_rgb(0x58, 0x6E, 0x75),
    attribute: Color32::from_rgb(0xB5, 0x89, 0x00),
    operator: Color32::from_rgb(0x85, 0x99, 0x00),
    punctuation: Color32::from_rgb(0x83, 0x94, 0x96),
    error: Color32::from_rgb(0xDC, 0x32, 0x2F),
};

/// Solarized Light — official Solarized palette and syntax mapping (altercation/solarized).
pub const SOLARIZED_LIGHT: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0xFD, 0xF6, 0xE3),
    foreground: Color32::from_rgb(0x65, 0x7B, 0x83),
    selection: Color32::from_rgb(0xEE, 0xE8, 0xD5),
    occurrence: Color32::from_rgba_premultiplied(180, 214, 180, 120),
    search: LIGHT_SEARCH,
    search_current: LIGHT_SEARCH_CURRENT,
    caret: Color32::from_rgb(0x07, 0x36, 0x42),
    gutter_bg: Color32::from_rgb(0xEE, 0xE8, 0xD5),
    gutter_fg: Color32::from_rgb(0x93, 0xA1, 0xA1),
    gutter_fg_active: Color32::from_rgb(0x07, 0x36, 0x42),
    marks_bg: Color32::from_rgb(224, 214, 188),
    mark_added: Color32::from_rgb(0x85, 0x99, 0x00),
    mark_modified: Color32::from_rgb(0x26, 0x8B, 0xD2),
    mark_deleted: Color32::from_rgb(0xDC, 0x32, 0x2F),
    keyword: Color32::from_rgb(0x85, 0x99, 0x00),
    type_: Color32::from_rgb(0xB5, 0x89, 0x00),
    function: Color32::from_rgb(0x26, 0x8B, 0xD2),
    variable: Color32::from_rgb(0x26, 0x8B, 0xD2),
    constant: Color32::from_rgb(0xCB, 0x4B, 0x16),
    string: Color32::from_rgb(0x2A, 0xA1, 0x98),
    escape: Color32::from_rgb(0xCB, 0x4B, 0x16),
    number: Color32::from_rgb(0xD3, 0x36, 0x82),
    comment: Color32::from_rgb(0x58, 0x6E, 0x75),
    doc_comment: Color32::from_rgb(0x58, 0x6E, 0x75),
    attribute: Color32::from_rgb(0xB5, 0x89, 0x00),
    operator: Color32::from_rgb(0x85, 0x99, 0x00),
    punctuation: Color32::from_rgb(0x65, 0x7B, 0x83),
    error: Color32::from_rgb(0xDC, 0x32, 0x2F),
};

/// GitHub Dark Default — palette from primer/github-vscode-theme and GitHub Primer primitives.
pub const GITHUB_DARK: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x0D, 0x11, 0x17),
    foreground: Color32::from_rgb(0xF0, 0xF6, 0xFC),
    selection: Color32::from_rgba_premultiplied(22, 56, 101, 102),
    occurrence: Color32::from_rgba_premultiplied(46, 74, 46, 90),
    search: Color32::from_rgba_premultiplied(63, 46, 10, 77),
    search_current: Color32::from_rgb(0x9E, 0x6A, 0x03),
    caret: Color32::from_rgb(0xF0, 0xF6, 0xFC),
    gutter_bg: Color32::from_rgb(0x0D, 0x11, 0x17),
    gutter_fg: Color32::from_rgb(0x91, 0x98, 0xA1),
    gutter_fg_active: Color32::from_rgb(0xF0, 0xF6, 0xFC),
    marks_bg: Color32::from_rgb(28, 35, 47),
    mark_added: Color32::from_rgba_premultiplied(18, 64, 27, 102),
    mark_modified: Color32::from_rgba_premultiplied(75, 51, 4, 102),
    mark_deleted: Color32::from_rgba_premultiplied(99, 32, 29, 102),
    keyword: Color32::from_rgb(0xFF, 0x7B, 0x72),
    type_: Color32::from_rgb(0xFF, 0xA6, 0x57),
    function: Color32::from_rgb(0xD2, 0xA8, 0xFF),
    variable: Color32::from_rgb(0xFF, 0xA6, 0x57),
    constant: Color32::from_rgb(0x79, 0xC0, 0xFF),
    string: Color32::from_rgb(0xA5, 0xD6, 0xFF),
    escape: Color32::from_rgb(0xFF, 0x7B, 0x72),
    number: Color32::from_rgb(0x79, 0xC0, 0xFF),
    comment: Color32::from_rgb(0x91, 0x98, 0xA1),
    doc_comment: Color32::from_rgb(0x91, 0x98, 0xA1),
    attribute: Color32::from_rgb(0x79, 0xC0, 0xFF),
    operator: Color32::from_rgb(0xFF, 0x7B, 0x72),
    punctuation: Color32::from_rgb(0xF0, 0xF6, 0xFC),
    error: Color32::from_rgb(0xF8, 0x51, 0x49),
};

/// Borland Blue — palette from ahsodex/borland-blue-vscode-theme.
pub const BORLAND: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x00, 0x00, 0x8B),
    foreground: Color32::from_rgb(0xF2, 0xF2, 0x00),
    selection: Color32::from_rgb(0x0D, 0x6F, 0x86),
    occurrence: Color32::from_rgba_premultiplied(18, 54, 66, 70),
    search: Color32::from_rgba_premultiplied(100, 76, 24, 102),
    search_current: Color32::from_rgba_premultiplied(149, 115, 35, 153),
    caret: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    gutter_bg: Color32::from_rgb(0x00, 0x00, 0x8B),
    gutter_fg: Color32::from_rgb(0x43, 0xC5, 0xF2),
    gutter_fg_active: Color32::from_rgb(0x7D, 0xDE, 0xF2),
    marks_bg: Color32::from_rgb(16, 16, 168),
    mark_added: Color32::from_rgb(0x63, 0xC6, 0x75),
    mark_modified: Color32::from_rgb(0xF9, 0xBF, 0x3B),
    mark_deleted: Color32::from_rgb(0xF2, 0x49, 0x49),
    keyword: Color32::from_rgb(0xE8, 0xEA, 0xF2),
    type_: Color32::from_rgb(0xF2, 0xAA, 0x43),
    function: Color32::from_rgb(0xF2, 0x69, 0xBD),
    variable: Color32::from_rgb(0xB6, 0xBD, 0xCE),
    constant: Color32::from_rgb(0x69, 0xDB, 0xF2),
    string: Color32::from_rgb(0x69, 0xDB, 0xF2),
    escape: Color32::from_rgb(0xF2, 0xAA, 0x43),
    number: Color32::from_rgb(0x69, 0xDB, 0xF2),
    comment: Color32::from_rgb(0x9B, 0xA0, 0xAF),
    doc_comment: Color32::from_rgb(0x9B, 0xA0, 0xAF),
    attribute: Color32::from_rgb(0xF2, 0x69, 0xBD),
    operator: Color32::from_rgb(0xF2, 0xAA, 0x43),
    punctuation: Color32::from_rgb(0xF2, 0xF2, 0x00),
    error: Color32::from_rgb(0xF2, 0x49, 0x49),
};

/// Cobalt — original TextMate theme by Jacob Rus (kballard/textmate-bundles/Themes/Cobalt.tmTheme).
pub const COBALT: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x00, 0x22, 0x40),
    foreground: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    selection: Color32::from_rgb(0xB3, 0x65, 0x39),
    occurrence: Color32::from_rgba_premultiplied(70, 40, 22, 100),
    search: DARK_SEARCH,
    search_current: DARK_SEARCH_CURRENT,
    caret: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    gutter_bg: Color32::from_rgb(0x00, 0x22, 0x40),
    gutter_fg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    gutter_fg_active: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    marks_bg: Color32::from_rgb(8, 48, 88),
    mark_added: Color32::from_rgb(0x3A, 0xD9, 0x00),
    mark_modified: Color32::from_rgb(0xFF, 0x9D, 0x00),
    mark_deleted: Color32::from_rgb(0xFF, 0x62, 0x8C),
    keyword: Color32::from_rgb(0xFF, 0x9D, 0x00),
    type_: Color32::from_rgb(0xFF, 0xDD, 0x00),
    function: Color32::from_rgb(0xFF, 0xEE, 0x80),
    variable: Color32::from_rgb(0xCC, 0xCC, 0xCC),
    constant: Color32::from_rgb(0xFF, 0x62, 0x8C),
    string: Color32::from_rgb(0x3A, 0xD9, 0x00),
    escape: Color32::from_rgb(0xFF, 0xEE, 0x80),
    number: Color32::from_rgb(0xFF, 0x62, 0x8C),
    comment: Color32::from_rgb(0x00, 0x88, 0xFF),
    doc_comment: Color32::from_rgb(0x00, 0x88, 0xFF),
    attribute: Color32::from_rgb(0xFF, 0xDD, 0x00),
    operator: Color32::from_rgb(0xFF, 0x9D, 0x00),
    punctuation: Color32::from_rgb(0xE1, 0xEF, 0xFF),
    error: Color32::from_rgb(0xFF, 0x1E, 0x00),
};

/// Cobalt2 — palette from wesbos/cobalt2-vscode and wesbos/cobalt2.
pub const COBALT2: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x19, 0x35, 0x49),
    foreground: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    selection: Color32::from_rgb(0x00, 0x50, 0xA4),
    occurrence: Color32::from_rgba_premultiplied(0, 28, 58, 90),
    search: Color32::from_rgba_premultiplied(81, 85, 6, 102),
    search_current: Color32::from_rgba_premultiplied(102, 46, 0, 102),
    caret: Color32::from_rgb(0xFF, 0xC6, 0x00),
    gutter_bg: Color32::from_rgb(0x12, 0x27, 0x38),
    gutter_fg: Color32::from_rgb(0xAA, 0xAA, 0xAA),
    gutter_fg_active: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    marks_bg: Color32::from_rgb(30, 56, 78),
    mark_added: Color32::from_rgb(0x3C, 0x9F, 0x4A),
    mark_modified: Color32::from_rgb(0xFF, 0xC6, 0x00),
    mark_deleted: Color32::from_rgb(0xA2, 0x29, 0x29),
    keyword: Color32::from_rgb(0xFF, 0x9D, 0x00),
    type_: Color32::from_rgb(0xFB, 0x94, 0xFF),
    function: Color32::from_rgb(0xFF, 0xC6, 0x00),
    variable: Color32::from_rgb(0xE1, 0xEF, 0xFF),
    constant: Color32::from_rgb(0xFF, 0x62, 0x8C),
    string: Color32::from_rgb(0xA5, 0xFF, 0x90),
    escape: Color32::from_rgb(0xFF, 0xEE, 0x80),
    number: Color32::from_rgb(0xFF, 0x62, 0x8C),
    comment: Color32::from_rgb(0x00, 0x88, 0xFF),
    doc_comment: Color32::from_rgb(0x00, 0x88, 0xFF),
    attribute: Color32::from_rgb(0xFF, 0xC6, 0x00),
    operator: Color32::from_rgb(0xFF, 0x9D, 0x00),
    punctuation: Color32::from_rgb(0xE1, 0xEF, 0xFF),
    error: Color32::from_rgb(0xF4, 0x45, 0x42),
};

/// Night Owl — palette from sdras/night-owl-vscode-theme.
pub const NIGHT_OWL: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x01, 0x16, 0x27),
    foreground: Color32::from_rgb(0xD6, 0xDE, 0xEB),
    selection: Color32::from_rgb(0x1D, 0x3B, 0x53),
    occurrence: Color32::from_rgba_premultiplied(46, 74, 46, 90),
    search: Color32::from_rgba_premultiplied(6, 49, 68, 93),
    search_current: Color32::from_rgba_premultiplied(45, 60, 72, 121),
    caret: Color32::from_rgb(0x80, 0xA4, 0xC2),
    gutter_bg: Color32::from_rgb(0x01, 0x16, 0x27),
    gutter_fg: Color32::from_rgb(0x4B, 0x64, 0x79),
    gutter_fg_active: Color32::from_rgb(0xC5, 0xE4, 0xFD),
    marks_bg: Color32::from_rgb(12, 36, 58),
    mark_added: Color32::from_rgb(0x9C, 0xCC, 0x65),
    mark_modified: Color32::from_rgb(0xE2, 0xB9, 0x3D),
    mark_deleted: Color32::from_rgb(0xEF, 0x53, 0x50),
    keyword: Color32::from_rgb(0xC7, 0x92, 0xEA),
    type_: Color32::from_rgb(0xFF, 0xCB, 0x8B),
    function: Color32::from_rgb(0x82, 0xAA, 0xFF),
    variable: Color32::from_rgb(0xC5, 0xE4, 0x78),
    constant: Color32::from_rgb(0x82, 0xAA, 0xFF),
    string: Color32::from_rgb(0xEC, 0xC4, 0x8D),
    escape: Color32::from_rgb(0xF7, 0x8C, 0x6C),
    number: Color32::from_rgb(0xF7, 0x8C, 0x6C),
    comment: Color32::from_rgb(0x63, 0x77, 0x77),
    doc_comment: Color32::from_rgb(0x63, 0x77, 0x77),
    attribute: Color32::from_rgb(0xC7, 0x92, 0xEA),
    operator: Color32::from_rgb(0x7F, 0xDB, 0xCA),
    punctuation: Color32::from_rgb(0xD6, 0xDE, 0xEB),
    error: Color32::from_rgb(0xEF, 0x53, 0x50),
};

/// Tokyo Night — palette from enkia/tokyo-night-vscode-theme.
pub const TOKYO_NIGHT: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x1A, 0x1B, 0x26),
    foreground: Color32::from_rgb(0xA9, 0xB1, 0xD6),
    selection: Color32::from_rgba_premultiplied(25, 28, 38, 77),
    occurrence: Color32::from_rgba_premultiplied(32, 36, 49, 100),
    search: Color32::from_rgba_premultiplied(24, 36, 64, 102),
    search_current: Color32::from_rgba_premultiplied(24, 36, 64, 102),
    caret: Color32::from_rgb(0xC0, 0xCA, 0xF5),
    gutter_bg: Color32::from_rgb(0x1A, 0x1B, 0x26),
    gutter_fg: Color32::from_rgb(0x36, 0x3B, 0x54),
    gutter_fg_active: Color32::from_rgb(0x78, 0x7C, 0x99),
    marks_bg: Color32::from_rgb(42, 45, 66),
    mark_added: Color32::from_rgb(0x16, 0x48, 0x46),
    mark_modified: Color32::from_rgb(0x39, 0x4B, 0x70),
    mark_deleted: Color32::from_rgb(0x82, 0x3C, 0x41),
    keyword: Color32::from_rgb(0xBB, 0x9A, 0xF7),
    type_: Color32::from_rgb(0x0D, 0xB9, 0xD7),
    function: Color32::from_rgb(0x7A, 0xA2, 0xF7),
    variable: Color32::from_rgb(0xC0, 0xCA, 0xF5),
    constant: Color32::from_rgb(0xFF, 0x9E, 0x64),
    string: Color32::from_rgb(0x9E, 0xCE, 0x6A),
    escape: Color32::from_rgb(0x89, 0xDD, 0xFF),
    number: Color32::from_rgb(0xFF, 0x9E, 0x64),
    comment: Color32::from_rgb(0x51, 0x59, 0x7D),
    doc_comment: Color32::from_rgb(0x5A, 0x63, 0x8C),
    attribute: Color32::from_rgb(0xBB, 0x9A, 0xF7),
    operator: Color32::from_rgb(0x89, 0xDD, 0xFF),
    punctuation: Color32::from_rgb(0x9A, 0xBD, 0xF5),
    error: Color32::from_rgb(0xFF, 0x53, 0x70),
};

/// Nord — palette and syntax roles from nordtheme/nord (src/nord.scss).
pub const NORD: EditorPalette = EditorPalette {
    background: Color32::from_rgb(0x2E, 0x34, 0x40),
    foreground: Color32::from_rgb(0xD8, 0xDE, 0xE9),
    selection: Color32::from_rgb(0x43, 0x4C, 0x5E),
    occurrence: Color32::from_rgba_premultiplied(24, 27, 33, 90),
    search: DARK_SEARCH,
    search_current: DARK_SEARCH_CURRENT,
    caret: Color32::from_rgb(0xEC, 0xEF, 0xF4),
    gutter_bg: Color32::from_rgb(0x2E, 0x34, 0x40),
    gutter_fg: Color32::from_rgb(0x4C, 0x56, 0x6A),
    gutter_fg_active: Color32::from_rgb(0xD8, 0xDE, 0xE9),
    marks_bg: Color32::from_rgb(59, 68, 85),
    mark_added: Color32::from_rgb(0xA3, 0xBE, 0x8C),
    mark_modified: Color32::from_rgb(0x88, 0xC0, 0xD0),
    mark_deleted: Color32::from_rgb(0xBF, 0x61, 0x6A),
    keyword: Color32::from_rgb(0x81, 0xA1, 0xC1),
    type_: Color32::from_rgb(0x8F, 0xBC, 0xBB),
    function: Color32::from_rgb(0x88, 0xC0, 0xD0),
    variable: Color32::from_rgb(0xD8, 0xDE, 0xE9),
    constant: Color32::from_rgb(0xD8, 0xDE, 0xE9),
    string: Color32::from_rgb(0xA3, 0xBE, 0x8C),
    escape: Color32::from_rgb(0xEB, 0xCB, 0x8B),
    number: Color32::from_rgb(0xB4, 0x8E, 0xAD),
    comment: Color32::from_rgb(0x4C, 0x56, 0x6A),
    doc_comment: Color32::from_rgb(0x4C, 0x56, 0x6A),
    attribute: Color32::from_rgb(0xD0, 0x87, 0x70),
    operator: Color32::from_rgb(0x81, 0xA1, 0xC1),
    punctuation: Color32::from_rgb(0xEC, 0xEF, 0xF4),
    error: Color32::from_rgb(0xBF, 0x61, 0x6A),
};

/// Resolve the chosen editor scheme, consulting the interface theme only for `Auto`.
pub fn palette_of(choice: EditorTheme, interface: Theme) -> EditorPalette {
    match choice {
        EditorTheme::Auto => match interface {
            Theme::Dark => DARK,
            Theme::Light => LIGHT,
        },
        EditorTheme::Dark => DARK,
        EditorTheme::Light => LIGHT,
        EditorTheme::Monokai => MONOKAI,
        EditorTheme::Dracula => DRACULA,
        EditorTheme::OneDark => ONE_DARK,
        EditorTheme::SolarizedDark => SOLARIZED_DARK,
        EditorTheme::SolarizedLight => SOLARIZED_LIGHT,
        EditorTheme::GithubDark => GITHUB_DARK,
        EditorTheme::Borland => BORLAND,
        EditorTheme::Cobalt => COBALT,
        EditorTheme::Cobalt2 => COBALT2,
        EditorTheme::NightOwl => NIGHT_OWL,
        EditorTheme::TokyoNight => TOKYO_NIGHT,
        EditorTheme::Nord => NORD,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::EditorTheme;

    #[test]
    fn an_explicit_editor_theme_is_independent_of_the_interface_theme() {
        assert_eq!(palette_of(EditorTheme::Dark, Theme::Light), DARK);
        assert_eq!(palette_of(EditorTheme::Light, Theme::Dark), LIGHT);
        assert_eq!(palette_of(EditorTheme::Monokai, Theme::Light), MONOKAI);
        assert_eq!(
            palette_of(EditorTheme::GithubDark, Theme::Light),
            GITHUB_DARK
        );
    }

    #[test]
    fn the_automatic_editor_theme_follows_the_interface() {
        assert_eq!(palette_of(EditorTheme::Auto, Theme::Dark), DARK);
        assert_eq!(palette_of(EditorTheme::Auto, Theme::Light), LIGHT);
    }

    #[test]
    fn the_editor_colours_match_the_existing_dark_and_light_schemes() {
        assert_eq!(DARK.background, Color32::from_rgb(0x15, 0x1D, 0x2B));
        assert_eq!(LIGHT.background, Color32::WHITE);
        assert_eq!(
            DARK.token(TokenKind::Keyword),
            Color32::from_rgb(197, 134, 192)
        );
        assert_eq!(
            LIGHT.token(TokenKind::Keyword),
            Color32::from_rgb(160, 32, 160)
        );
        assert_eq!(
            DARK.token(TokenKind::String),
            Color32::from_rgb(206, 145, 120)
        );
        assert_eq!(
            LIGHT.token(TokenKind::String),
            Color32::from_rgb(170, 60, 20)
        );
        assert_eq!(
            DARK.token(TokenKind::Comment),
            Color32::from_rgb(106, 153, 85)
        );
    }

    #[test]
    fn every_named_editor_theme_has_its_own_colours() {
        let themes: Vec<EditorTheme> = EditorTheme::ALL
            .into_iter()
            .filter(|theme| *theme != EditorTheme::Auto)
            .collect();
        assert!(themes.len() >= 6, "fewer than six built-in editor themes");
        let mut signatures = std::collections::BTreeSet::new();
        for theme in &themes {
            let p = palette_of(*theme, Theme::Dark);
            assert_ne!(p.foreground, p.background, "{theme:?} has invisible text");
            assert_ne!(
                p.keyword, p.foreground,
                "{theme:?} does not colour keywords"
            );
            assert_ne!(p.string, p.keyword, "{theme:?} does not separate strings");
            let signature = (
                p.background.to_array(),
                p.keyword.to_array(),
                p.string.to_array(),
            );
            assert!(
                signatures.insert(signature),
                "{theme:?} duplicates another theme's background and token colours"
            );
        }
    }
}
