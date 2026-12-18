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
pub enum Visibility {
    #[default]
    Show,
    Redact,
    Hide,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub app_id: Option<String>,
    pub lines: [Vec<String>; 2],
    #[serde(default)]
    pub ship_visibility: Visibility,
    #[serde(default)]
    pub location_visibility: Visibility,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            app_id: None,
            lines: [vec!["ship".into()], vec!["location".into()]],
            ship_visibility: Visibility::Show,
            location_visibility: Visibility::Show,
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
        let mut selected = HashSet::new();
        for id in self.lines.iter().flatten() {
            ensure!(IDS.contains(id), "Unknown field {id}");
            ensure!(selected.insert(id), "Duplicate field {id}");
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
