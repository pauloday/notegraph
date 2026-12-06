//! User settings, stored as a small `key = value` text file (a subset of
//! TOML) that the user edits directly.

/// Font sizes outside this range are ignored, keeping the last valid size.
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 6.0..=96.0;

/// What a new settings file contains.
pub const DEFAULT_SETTINGS: &str = "\
# notegraph settings. Changes apply as you type and save automatically.

# Text size in pixels (before display scaling), 6 to 96.
font_size = 16
";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub font_size: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { font_size: 16.0 }
    }
}

impl Settings {
    /// Reads settings from `text`, starting from `base`: keys that are
    /// missing, unknown or invalid leave `base`'s value in place, so a half
    /// typed value never resets anything.
    pub fn parse(text: &str, base: Settings) -> Settings {
        let mut settings = base;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            if key.trim() == "font_size" {
                if let Some(size) = value
                    .parse::<f32>()
                    .ok()
                    .filter(|s| FONT_SIZE_RANGE.contains(s))
                {
                    settings.font_size = size;
                }
            }
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_parses_to_defaults() {
        assert_eq!(
            Settings::parse(DEFAULT_SETTINGS, Settings { font_size: 30.0 }),
            Settings::default()
        );
    }

    #[test]
    fn reads_font_size_with_comments_and_quotes() {
        let base = Settings::default();
        assert_eq!(Settings::parse("font_size = 20", base).font_size, 20.0);
        assert_eq!(
            Settings::parse("font_size=13.5 # small", base).font_size,
            13.5
        );
        assert_eq!(
            Settings::parse("  font_size = \"22\"", base).font_size,
            22.0
        );
    }

    #[test]
    fn invalid_or_partial_values_keep_the_previous_size() {
        let base = Settings { font_size: 18.0 };
        for text in [
            "font_size = ",
            "font_size = 2",
            "font_size = 1e9",
            "font_size = big",
            "# font_size = 30",
            "",
        ] {
            assert_eq!(Settings::parse(text, base).font_size, 18.0, "{text:?}");
        }
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let base = Settings::default();
        assert_eq!(
            Settings::parse("theme = dark\nfont_size = 19", base).font_size,
            19.0
        );
    }
}
