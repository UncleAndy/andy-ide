//! The editor's own monospace families.
//!
//! Each family is registered under a `FontFamily::Name` of its own, so choosing an editor font
//! neither replaces nor depends on the window's `FontFamily::Monospace` (used by Markdown code
//! spans and the terminal). The selected family is placed first and the window's DejaVu/OpenMoji
//! fallbacks stay behind it, so arrows and emoji keep drawing.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};
use ide_core::{EDITOR_FONT_SIZE_MAX, EDITOR_FONT_SIZE_MIN, EditorFont};

pub const HACK_FAMILY: &str = "editor-hack";
pub const JETBRAINS_MONO_FAMILY: &str = "editor-jetbrains-mono";
pub const GEIST_MONO_FAMILY: &str = "editor-geist-mono";

/// The named family for an editor font choice.
pub fn family(font: EditorFont) -> FontFamily {
    match font {
        EditorFont::Hack => FontFamily::Name(HACK_FAMILY.into()),
        EditorFont::JetBrainsMono => FontFamily::Name(JETBRAINS_MONO_FAMILY.into()),
        EditorFont::GeistMono => FontFamily::Name(GEIST_MONO_FAMILY.into()),
    }
}

/// The editor's font id: its own family and its own clamped size.
pub fn font_id(font: EditorFont, size: f32) -> FontId {
    FontId::new(
        size.clamp(EDITOR_FONT_SIZE_MIN, EDITOR_FONT_SIZE_MAX),
        family(font),
    )
}

/// Adds the three editor families to a font definition set.
pub fn install_families(fonts: &mut FontDefinitions) {
    let hack = epaint_default_fonts::HACK_REGULAR;
    let jetbrains = shadcn_egui::fonts::files(shadcn_egui::FontName::JetbrainsMono)
        .map(|files| files.face(400).data)
        .unwrap_or(hack);
    let geist = shadcn_egui::fonts::files(shadcn_egui::FontName::GeistMono)
        .map(|files| files.face(400).data)
        .unwrap_or(hack);

    add_family(fonts, HACK_FAMILY, "editor-hack", hack);
    add_family(
        fonts,
        JETBRAINS_MONO_FAMILY,
        "editor-jetbrains-mono",
        jetbrains,
    );
    add_family(fonts, GEIST_MONO_FAMILY, "editor-geist-mono", geist);
}

fn add_family(fonts: &mut FontDefinitions, family: &str, key: &str, bytes: &'static [u8]) {
    fonts
        .font_data
        .insert(key.to_owned(), Arc::new(FontData::from_static(bytes)));
    fonts.families.insert(
        FontFamily::Name(family.into()),
        vec![
            key.to_owned(),
            "dejavu-sans".to_owned(),
            "openmoji-black".to_owned(),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_font_is_its_own_named_family() {
        let hack = font_id(EditorFont::Hack, 13.0);
        assert_eq!(hack.family, FontFamily::Name(HACK_FAMILY.into()));
        assert_eq!(hack.size, 13.0);
        assert_eq!(
            font_id(EditorFont::JetBrainsMono, 18.0).family,
            FontFamily::Name(JETBRAINS_MONO_FAMILY.into())
        );
        assert_eq!(
            font_id(EditorFont::GeistMono, 2.0).size,
            EDITOR_FONT_SIZE_MIN
        );
        assert_eq!(
            font_id(EditorFont::GeistMono, 200.0).size,
            EDITOR_FONT_SIZE_MAX
        );
    }

    #[test]
    fn the_font_definitions_carry_all_editor_families() {
        let mut fonts = crate::ui::fonts_with_fallback();
        // `fonts_with_fallback` already installs them; installing again is idempotent.
        install_families(&mut fonts);
        for name in [HACK_FAMILY, JETBRAINS_MONO_FAMILY, GEIST_MONO_FAMILY] {
            let family = FontFamily::Name(name.into());
            let faces = fonts
                .families
                .get(&family)
                .unwrap_or_else(|| panic!("{name} is missing"));
            assert_eq!(faces.len(), 3, "{name} lost its fallbacks");
            assert_eq!(faces[0], name, "{name} does not lead with its own face");
            assert_eq!(faces[1], "dejavu-sans");
            assert_eq!(faces[2], "openmoji-black");
        }
        // The window's monospace family is not replaced by an editor family.
        let mono = fonts
            .families
            .get(&FontFamily::Monospace)
            .expect("the window's Monospace family");
        assert!(!mono.iter().any(|key| key.starts_with("editor-")));
    }
}
