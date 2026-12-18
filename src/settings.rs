use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::fields;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Show,
    Redact,
    Hide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationDetail {
    #[default]
    Full,
    First,
    FirstTwo,
    FirstThree,
    Last,
    Jurisdiction,
    Custom,
}

impl LocationDetail {
    pub fn levels<T>(self, path: &[T]) -> &[T] {
        match self {
            Self::Full => path,
            Self::First => &path[..path.len().min(1)],
            Self::FirstTwo => &path[..path.len().min(2)],
            Self::FirstThree => &path[..path.len().min(3)],
            Self::Last => &path[path.len().saturating_sub(1)..],
            Self::Jurisdiction | Self::Custom => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Pill {
    Field(String),
    Text { text: String },
}

impl From<&str> for Pill {
    fn from(id: &str) -> Self {
        Self::Field(id.to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub app_id: Option<String>,
    #[serde(default)]
    pub theme: Theme,
    pub lines: [Vec<Pill>; 2],
    #[serde(default)]
    pub ship_visibility: Visibility,
    #[serde(default)]
    pub location_visibility: Visibility,
    #[serde(default)]
    pub location_detail: LocationDetail,
    #[serde(default)]
    pub location_text: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            app_id: None,
            theme: Theme::System,
            lines: [vec!["ship".into()], vec!["location".into()]],
            ship_visibility: Visibility::Show,
            location_visibility: Visibility::Show,
            location_detail: LocationDetail::Full,
            location_text: String::new(),
        }
    }
}

pub fn config_path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("Could not find the user configuration directory")?
        .join("star-presence")
        .join("settings.json"))
}

pub fn application_id(id: &str) -> Result<String, String> {
    if id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n != 0) {
        Ok(id.to_owned())
    } else {
        Err("Enter a numeric Discord Application ID.".into())
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        static IDS: LazyLock<HashSet<String>> =
            LazyLock::new(|| fields::catalog().into_iter().map(|f| f.id).collect());
        if let Some(id) = &self.app_id {
            application_id(id).map_err(anyhow::Error::msg)?;
        }
        ensure!(
            self.location_text.chars().count() <= 128
                && !self.location_text.contains(char::is_control),
            "Use one line of up to 128 characters for the location label."
        );
        if self.location_detail == LocationDetail::Custom
            && self.location_visibility == Visibility::Show
        {
            ensure!(
                self.location_text.trim().chars().count() >= 2,
                "Enter at least two characters for the location label."
            );
        }
        let mut selected = HashSet::new();
        for pill in self.lines.iter().flatten() {
            match pill {
                Pill::Field(id) => {
                    ensure!(IDS.contains(id), "Unknown field {id}");
                    ensure!(selected.insert(id), "Duplicate field {id}");
                }
                Pill::Text { text } => ensure!(
                    !text.trim().is_empty()
                        && !text.contains(char::is_control)
                        && text.chars().count() <= 128,
                    "Use one line of 1 to 128 characters for each text pill."
                ),
            }
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let json = match fs::read(path) {
            Ok(data) => data,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err.into()),
        };
        let settings: Settings = serde_json::from_slice(&json)?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let folder = path.parent().context("Missing settings directory")?;
        fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_defaults_to_system_and_survives_restart() {
        let mut settings: Settings = serde_json::from_str(r#"{"lines":[["ship"],[]]}"#).unwrap();
        assert_eq!(settings.theme, Theme::System);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for theme in [Theme::Dark, Theme::Light, Theme::System] {
            settings.theme = theme;
            settings.save(&path).unwrap();
            assert_eq!(Settings::load(&path).unwrap(), settings);
        }
        assert!(
            serde_json::from_str::<Settings>(r#"{"lines":[[],[]],"theme":"unknown"}"#).is_err()
        );
    }

    #[test]
    fn old_layouts_default_to_full_location_and_custom_labels_persist() {
        let mut settings: Settings = serde_json::from_str(
            r#"{"lines":[["location"],["ship"]],"location_visibility":"show"}"#,
        )
        .unwrap();
        assert_eq!(settings.location_detail, LocationDetail::Full);
        settings.location_detail = LocationDetail::Custom;
        assert!(settings.validate().is_err());
        settings.location_text = "x".repeat(129);
        assert!(settings.validate().is_err());
        settings.location_text = "Near home".into();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.json");
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }

    #[test]
    fn text_pills_are_distinct_from_field_ids_and_allow_duplicates() {
        let json = r#"{"lines":[["location",{"text":"ship"}],[{"text":"ship"}]]}"#;
        let mut settings: Settings = serde_json::from_str(json).unwrap();
        settings.validate().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.json");
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        for text in [" ".into(), "a\nb".into(), "x".repeat(129)] {
            settings.lines[1] = vec![Pill::Text { text }];
            assert!(settings.validate().is_err());
        }
    }

    #[test]
    fn rejects_invalid_ids_duplicates_and_unknown_fields() {
        let mut settings = Settings::default();
        assert!(settings.validate().is_ok());
        settings.lines[1] = vec!["ship".into()];
        assert!(settings.validate().is_err());
        settings.lines[1] = vec!["unknown".into()];
        assert!(settings.validate().is_err());
        assert!(application_id("some token").is_err());
        assert!(application_id("0").is_err());
    }

    #[test]
    fn empty_layout_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut settings = Settings::load(&path).unwrap();
        settings.save(&path).unwrap();
        settings.lines = Default::default();
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
    }
}
