//! The fonts the browser build ships (served beside the page, under
//! `/fonts/` in the shim's files): DejaVu Sans Mono, in its four faces.

use std::path::PathBuf;

use crate::fonts::{FamilyFiles, FontFile, RenderOptions};

/// The one family shipped, which is also the system font.
const FAMILY: &str = "DejaVu Sans Mono";

fn file(name: &str) -> Option<FontFile> {
    Some(FontFile {
        path: PathBuf::from(format!("/fonts/{name}.ttf")),
        index: 0,
    })
}

/// Finds `family`, or the shipped font when it is empty.
pub fn locate(family: &str) -> Option<FamilyFiles> {
    let family = family.trim();
    if !family.is_empty() && !family.eq_ignore_ascii_case(FAMILY) {
        return None;
    }
    Some(FamilyFiles {
        family: FAMILY.to_owned(),
        regular: file("DejaVuSansMono")?,
        bold: file("DejaVuSansMono-Bold"),
        italic: file("DejaVuSansMono-Oblique"),
        bold_italic: file("DejaVuSansMono-BoldOblique"),
        options: RenderOptions {
            hinting: true,
            ..RenderOptions::default()
        },
    })
}

/// The monospace families there are.
pub fn monospace_families() -> Vec<String> {
    vec![FAMILY.to_owned()]
}
