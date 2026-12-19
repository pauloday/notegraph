//! Finding fonts through fontconfig: the system's monospace font, the
//! installed monospace families, and how the desktop wants text rendered.

#[cfg(not(target_arch = "wasm32"))]
use std::ffi::CString;
use std::path::PathBuf;

/// The browser build has no fontconfig: it ships its own font.
#[cfg(target_arch = "wasm32")]
pub use crate::web::fonts::{locate, monospace_families};

#[cfg(not(target_arch = "wasm32"))]
use fontconfig::{
    list_fonts, Fontconfig, ObjectSet, Pattern, FC_FAMILY, FC_FILE, FC_HINT_STYLE, FC_INDEX,
    FC_LCD_FILTER, FC_MONO, FC_RGBA, FC_SLANT, FC_SLANT_ITALIC, FC_SPACING, FC_WEIGHT,
    FC_WEIGHT_BOLD,
};

#[cfg(not(target_arch = "wasm32"))]
/// The generic family fontconfig maps to the desktop's monospace font.
const GENERIC_MONOSPACE: &str = "monospace";

/// A font file and the face inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct FontFile {
    pub path: PathBuf,
    pub index: u32,
}

/// The order of an LCD's color stripes, for subpixel rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Subpixel {
    #[default]
    None,
    Rgb,
    Bgr,
}

/// FreeType's LCD filters, which spread each subpixel's coverage over its
/// neighbours to tame color fringes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LcdFilter {
    #[default]
    Default,
    Light,
    None,
}

/// How the desktop asks for text to be rendered (fontconfig's `rgba`,
/// `hintstyle` and `lcdfilter`, as set by KDE's font settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderOptions {
    pub subpixel: Subpixel,
    pub filter: LcdFilter,
    /// Snap the x-height to the pixel grid ("slight" hinting and above).
    pub hinting: bool,
}

/// The faces of a family, and how to render them. Bold and italic faces
/// are `None` when the family has none (fontconfig would substitute
/// another face).
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyFiles {
    pub family: String,
    pub regular: FontFile,
    pub bold: Option<FontFile>,
    pub italic: Option<FontFile>,
    pub bold_italic: Option<FontFile>,
    pub options: RenderOptions,
}

impl FamilyFiles {
    /// The face for `bold` and `italic`, falling back to the nearest one
    /// installed. The flag says whether italic is real (else the caller
    /// slants the upright face).
    pub fn face(&self, bold: bool, italic: bool) -> (&FontFile, bool) {
        let bold_face = || self.bold.as_ref().filter(|_| bold);
        match (italic, bold) {
            (true, true) => self
                .bold_italic
                .as_ref()
                .or(self.italic.as_ref())
                .map(|f| (f, true))
                .unwrap_or((bold_face().unwrap_or(&self.regular), false)),
            (true, false) => self
                .italic
                .as_ref()
                .map_or((&self.regular, false), |f| (f, true)),
            (false, _) => (bold_face().unwrap_or(&self.regular), true),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// KDE's "Fixed width" font family from `kdeglobals`, if set.
fn kde_fixed_font() -> Option<String> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let text = std::fs::read_to_string(config_home.join("kdeglobals")).ok()?;
    parse_kde_fixed_font(&text)
}

/// The family in the `fixed=` key of `kdeglobals`' `[General]` group,
/// which looks like `fixed=Hack,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1`.
pub fn parse_kde_fixed_font(kdeglobals: &str) -> Option<String> {
    let mut in_general = false;
    for line in kdeglobals.lines().map(str::trim) {
        if line.starts_with('[') {
            in_general = line == "[General]";
        } else if in_general {
            if let Some(value) = line.strip_prefix("fixed=") {
                let family = value.split(',').next()?.trim();
                return (!family.is_empty()).then(|| family.to_owned());
            }
        }
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
/// Finds `family`, or the system font when it is empty. `None` if it is
/// not installed: fontconfig would substitute another font, which is not
/// what was asked for.
pub fn locate(family: &str) -> Option<FamilyFiles> {
    let fc = Fontconfig::new()?;
    let family = family.trim();
    if family.is_empty() {
        kde_fixed_font()
            .and_then(|kde| load_family(&fc, &kde, true))
            .or_else(|| load_family(&fc, GENERIC_MONOSPACE, false))
    } else {
        load_family(&fc, family, true)
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// The regular and bold faces of `family`. With `exact`, `None` unless
/// fontconfig found that very family.
fn load_family(fc: &Fontconfig, family: &str, exact: bool) -> Option<FamilyFiles> {
    let (found, regular, options) = matched(fc, family, false, false)?;
    if exact && !found.eq_ignore_ascii_case(family) {
        return None;
    }
    let variant = |bold, italic| {
        matched(fc, &found, bold, italic)
            .filter(|(variant_family, file, _)| variant_family == &found && file != &regular)
            .map(|(_, file, _)| file)
    };
    Some(FamilyFiles {
        bold: variant(true, false),
        italic: variant(false, true),
        bold_italic: variant(true, true).filter(|f| Some(f) != variant(true, false).as_ref()),
        family: found,
        regular,
        options,
    })
}

#[cfg(not(target_arch = "wasm32"))]
/// fontconfig's best match for `family`, bold and/or italic: the matched
/// family, its file and the render options configured for it.
fn matched(
    fc: &Fontconfig,
    family: &str,
    bold: bool,
    italic: bool,
) -> Option<(String, FontFile, RenderOptions)> {
    let mut pattern = Pattern::new(fc).ok()?;
    pattern
        .add_string(FC_FAMILY, &CString::new(family).ok()?)
        .ok()?;
    if bold {
        pattern.add_integer(FC_WEIGHT, FC_WEIGHT_BOLD).ok()?;
    }
    if italic {
        pattern.add_integer(FC_SLANT, FC_SLANT_ITALIC).ok()?;
    }
    let found = pattern.font_match().ok()?;
    let name = found.get_string(FC_FAMILY).ok()?.to_owned();
    let file = FontFile {
        path: PathBuf::from(found.get_string(FC_FILE).ok()?),
        index: found.get_int(FC_INDEX).unwrap_or(0).max(0) as u32,
    };
    let options = RenderOptions {
        subpixel: match found.get_int(FC_RGBA) {
            Ok(1) => Subpixel::Rgb,
            Ok(2) => Subpixel::Bgr,
            // Unknown, vertical stripes and none: grayscale.
            _ => Subpixel::None,
        },
        filter: match found.get_int(FC_LCD_FILTER) {
            Ok(0) => LcdFilter::None,
            Ok(2) => LcdFilter::Light,
            _ => LcdFilter::Default,
        },
        // 0 is hintnone; slight (1) and above snap to the pixel grid.
        hinting: found.get_int(FC_HINT_STYLE).is_ok_and(|style| style > 0),
    };
    Some((name, file, options))
}

#[cfg(not(target_arch = "wasm32"))]
/// The installed monospace families, sorted and without duplicates.
pub fn monospace_families() -> Vec<String> {
    let Some(fc) = Fontconfig::new() else {
        return Vec::new();
    };
    let (Ok(mut pattern), Ok(mut objects)) = (Pattern::new(&fc), ObjectSet::new(&fc)) else {
        return Vec::new();
    };
    if pattern.add_integer(FC_SPACING, FC_MONO).is_err() || objects.add(FC_FAMILY).is_err() {
        return Vec::new();
    }
    let Ok(set) = list_fonts(&pattern, Some(&objects)) else {
        return Vec::new();
    };
    let mut families: Vec<String> = set
        .iter()
        .filter_map(|p| p.get_string(FC_FAMILY).ok().map(str::to_owned))
        // Emoji fonts claim to be monospace but have no text glyphs.
        .filter(|family| !family.contains("Emoji"))
        .collect();
    families.sort_by_key(|f| f.to_lowercase());
    families.dedup();
    families
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_kde_fixed_font_from_the_general_group() {
        let text = "[Colors:View]\nfixed=Wrong,1\n\n[General]\nfont=Noto Sans,10\nfixed=Hack,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1\n";
        assert_eq!(parse_kde_fixed_font(text).as_deref(), Some("Hack"));
        assert_eq!(parse_kde_fixed_font("[General]\nfont=Noto Sans,10\n"), None);
        assert_eq!(parse_kde_fixed_font("[General]\nfixed=\n"), None);
    }

    // These need fontconfig and a monospace font, as the app itself does.
    #[test]
    fn finds_the_system_font_and_lists_monospace_families() {
        let system = locate("").expect("a monospace font must be installed");
        assert!(system.regular.path.exists());
        let families = monospace_families();
        assert!(!families.is_empty());
        assert!(families
            .windows(2)
            .all(|w| w[0].to_lowercase() <= w[1].to_lowercase()));
        let first = locate(&families[0]).expect("listed families can be loaded");
        assert!(first.family.eq_ignore_ascii_case(&families[0]));
    }

    #[test]
    fn faces_fall_back_to_the_nearest_installed_one() {
        let file = |name: &str| FontFile {
            path: PathBuf::from(name),
            index: 0,
        };
        let mut family = FamilyFiles {
            family: "F".into(),
            regular: file("r"),
            bold: Some(file("b")),
            italic: None,
            bold_italic: None,
            options: RenderOptions::default(),
        };
        assert_eq!(family.face(true, false), (&file("b"), true));
        assert_eq!(family.face(false, true), (&file("r"), false), "slanted");
        assert_eq!(family.face(true, true), (&file("b"), false));
        family.italic = Some(file("i"));
        assert_eq!(family.face(true, true), (&file("i"), true));
        assert_eq!(family.face(false, true), (&file("i"), true));
    }

    #[test]
    fn missing_families_are_not_substituted() {
        assert_eq!(locate("No Such Font Family 12345"), None);
    }
}
