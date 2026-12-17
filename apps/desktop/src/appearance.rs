use rune::{ColorScheme, prefs::Prefs};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    Auto,
    Light,
    Dark,
}

impl Appearance {
    pub fn load() -> Self {
        Prefs::open(crate::app_id())
            .get("theme")
            .unwrap_or_default()
    }

    pub fn save(self) -> bool {
        let mut prefs = Prefs::open(crate::app_id());
        prefs.is_persistent() && prefs.set("theme", &self).is_ok()
    }

    pub fn scheme(self) -> ColorScheme {
        match self {
            Self::Auto => ColorScheme::System,
            Self::Light => ColorScheme::Light,
            Self::Dark => ColorScheme::Dark,
        }
    }

    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            Self::Auto => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (follow system)",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::Auto,
        }
    }
}
