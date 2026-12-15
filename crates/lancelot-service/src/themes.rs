//! The global theme index (`~/.config/themes`) that mood-engine and other apps share: Base24
//! palettes with semantic colour roles, plus the "apply to all apps" selection in
//! `~/.local/state/themes/current.json`. Lancelot only reads it. Which theme applies depends on
//! the window's light or dark mode, so the UI resolves the choice (`app/src/lib/theme.svelte.ts`);
//! this module hands it everything it needs to do that.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// Light or dark, as a theme declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "lowercase")]
pub enum ThemeVariant {
    Dark,
    Light,
}

/// One theme with its roles resolved to colours (`#rrggbb`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ThemeView {
    /// The file name without `.json`; what Settings stores.
    pub id: String,
    pub name: String,
    pub variant: ThemeVariant,
    /// Role → colour. A role whose slot the palette lacks is left out.
    pub roles: BTreeMap<String, String>,
    /// `base00`–`base17` → colour.
    pub palette: BTreeMap<String, String>,
}

/// A theme id per appearance, as in `defaults.json` and `current.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ThemeSelection {
    #[serde(default)]
    pub dark: Option<String>,
    #[serde(default)]
    pub light: Option<String>,
}

/// Everything in the index. Empty when there is none, so the app keeps its own colours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ThemeIndex {
    /// Sorted by id. Files that do not parse are left out.
    pub themes: Vec<ThemeView>,
    /// The global selection ("apply to all apps"), e.g. from `mood-engine use`.
    pub current: ThemeSelection,
    /// The baseline for "System" when `current` has nothing for the appearance.
    pub defaults: ThemeSelection,
}

/// Where the index and the global selection live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeDirs {
    pub themes: PathBuf,
    pub state: PathBuf,
}

impl ThemeDirs {
    /// `$THEMES_DIR`, else `$XDG_CONFIG_HOME/themes`, else `~/.config/themes`; the state
    /// likewise from `$THEMES_STATE_DIR`, `$XDG_STATE_HOME/themes`, `~/.local/state/themes`.
    /// The same on macOS: not `~/Library/Application Support`.
    pub fn from_env() -> ThemeDirs {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("HOME").unwrap_or_default();
        ThemeDirs {
            themes: var("THEMES_DIR").unwrap_or_else(|| {
                var("XDG_CONFIG_HOME")
                    .unwrap_or_else(|| home.join(".config"))
                    .join("themes")
            }),
            state: var("THEMES_STATE_DIR").unwrap_or_else(|| {
                var("XDG_STATE_HOME")
                    .unwrap_or_else(|| home.join(".local").join("state"))
                    .join("themes")
            }),
        }
    }

    fn schemes(&self) -> PathBuf {
        self.themes.join("schemes")
    }

    fn current(&self) -> PathBuf {
        self.state.join("current.json")
    }

    /// The scheme files, sorted by id.
    fn scheme_files(&self) -> Vec<(String, PathBuf)> {
        let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(self.schemes())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let id = path
                    .file_name()?
                    .to_str()?
                    .strip_suffix(".json")?
                    .to_owned();
                Some((id, path))
            })
            .collect();
        files.sort();
        files
    }

    /// Reads the whole index. Never fails: whatever is missing or damaged is left out.
    pub fn read(&self) -> ThemeIndex {
        let roles = read_json(&self.themes.join("roles.json"))
            .and_then(|v| string_map(&v))
            .unwrap_or_default();
        let themes = self
            .scheme_files()
            .into_iter()
            .filter_map(|(id, path)| load_theme(id, &read_json(&path)?, &roles))
            .collect();
        let selection = |path: &Path| {
            read_json(path)
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        };
        ThemeIndex {
            themes,
            current: selection(&self.current()),
            defaults: selection(&self.themes.join("defaults.json")),
        }
    }

    /// Changes whenever anything the index is read from changes: a scheme, `roles.json` or
    /// `defaults.json` edited (also in the dotfiles repo the stow symlinks point into, since
    /// the metadata follows links), a scheme linked or unlinked, `current.json` written.
    /// Cheap enough to poll, which sidesteps the traps of watching symlinked files.
    pub fn fingerprint(&self) -> Vec<(PathBuf, Option<(SystemTime, u64)>)> {
        let mut files = vec![
            self.themes.join("roles.json"),
            self.themes.join("defaults.json"),
            self.current(),
        ];
        files.extend(self.scheme_files().into_iter().map(|(_, path)| path));
        files
            .into_iter()
            .map(|path| {
                let stamp = std::fs::metadata(&path)
                    .ok()
                    .and_then(|m| Some((m.modified().ok()?, m.len())));
                (path, stamp)
            })
            .collect()
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The string values of an object; anything else is ignored.
fn string_map(value: &Value) -> Option<BTreeMap<String, String>> {
    Some(
        value
            .as_object()?
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
    )
}

fn is_hex_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Merges the default roles with the theme's own (the theme wins) and resolves each: a `#…`
/// value is the colour itself, anything else a palette slot.
fn load_theme(
    id: String,
    file: &Value,
    default_roles: &BTreeMap<String, String>,
) -> Option<ThemeView> {
    let palette: BTreeMap<String, String> = string_map(file.get("palette")?)?
        .into_iter()
        .filter(|(_, colour)| is_hex_colour(colour))
        .map(|(slot, colour)| (slot, colour.to_ascii_lowercase()))
        .collect();
    let variant = serde_json::from_value(file.get("variant")?.clone()).ok()?;
    let mut mapping = default_roles.clone();
    mapping.extend(file.get("roles").and_then(string_map).unwrap_or_default());
    let roles = mapping
        .into_iter()
        .filter_map(|(role, reference)| {
            let colour = if reference.starts_with('#') {
                Some(reference.to_ascii_lowercase()).filter(|c| is_hex_colour(c))
            } else {
                palette.get(&reference).cloned()
            };
            Some((role, colour?))
        })
        .collect();
    let name = file
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| id.clone(), str::to_owned);
    Some(ThemeView {
        id,
        name,
        variant,
        roles,
        palette,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, ThemeDirs) {
        let tmp = tempfile::TempDir::new().unwrap();
        let dirs = ThemeDirs {
            themes: tmp.path().join("themes"),
            state: tmp.path().join("state"),
        };
        std::fs::create_dir_all(dirs.schemes()).unwrap();
        std::fs::create_dir_all(&dirs.state).unwrap();
        std::fs::write(
            dirs.themes.join("roles.json"),
            r##"{"bg": "base00", "fg": "base05", "accent": "base0D", "error": "base08"}"##,
        )
        .unwrap();
        (tmp, dirs)
    }

    fn scheme(dirs: &ThemeDirs, id: &str, text: &str) {
        std::fs::write(dirs.schemes().join(format!("{id}.json")), text).unwrap();
    }

    #[test]
    fn a_missing_index_is_empty() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dirs = ThemeDirs {
            themes: tmp.path().join("nothing"),
            state: tmp.path().join("nothing-either"),
        };
        assert_eq!(dirs.read(), ThemeIndex::default());
    }

    #[test]
    fn resolves_roles_with_the_themes_overrides() {
        let (_tmp, dirs) = dirs();
        scheme(
            &dirs,
            "night",
            r##"{"name": "Night", "variant": "dark",
                "palette": {"base00": "#111111", "base05": "#EEEEEE", "base0D": "#3366ff", "base09": "#ff8800"},
                "roles": {"accent": "base09", "fg": "#ABCDEF", "nope": "base99"}}"##,
        );
        let index = dirs.read();
        let night = &index.themes[0];
        assert_eq!(night.id, "night");
        assert_eq!(night.variant, ThemeVariant::Dark);
        assert_eq!(night.roles["bg"], "#111111");
        assert_eq!(night.roles["fg"], "#abcdef");
        assert_eq!(night.roles["accent"], "#ff8800");
        // The palette has no base08, and base99 does not exist: left for the app's fallback.
        assert!(!night.roles.contains_key("error"));
        assert!(!night.roles.contains_key("nope"));
        assert_eq!(night.palette["base05"], "#eeeeee");
    }

    #[test]
    fn skips_damaged_files_and_sorts_by_id() {
        let (_tmp, dirs) = dirs();
        let ok = r##"{"variant": "light", "palette": {"base00": "#ffffff"}}"##;
        scheme(&dirs, "b", ok);
        scheme(&dirs, "a", ok);
        scheme(&dirs, "broken", "{ not json");
        scheme(
            &dirs,
            "no-variant",
            r##"{"palette": {"base00": "#ffffff"}}"##,
        );
        std::fs::write(dirs.schemes().join("notes.txt"), "hi").unwrap();
        let ids: Vec<_> = dirs.read().themes.into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(dirs.read().themes[0].name, "a");
    }

    #[test]
    fn reads_both_selections() {
        let (_tmp, dirs) = dirs();
        std::fs::write(
            dirs.themes.join("defaults.json"),
            r#"{"dark": "night", "light": "day"}"#,
        )
        .unwrap();
        std::fs::write(dirs.current(), r#"{"dark": "dusk", "extra": 1}"#).unwrap();
        let index = dirs.read();
        assert_eq!(index.defaults.light.as_deref(), Some("day"));
        assert_eq!(index.current.dark.as_deref(), Some("dusk"));
        assert_eq!(index.current.light, None);
    }

    #[test]
    fn the_fingerprint_sees_edits_and_new_schemes() {
        let (_tmp, dirs) = dirs();
        let before = dirs.fingerprint();
        std::fs::write(dirs.current(), r#"{"dark": "night"}"#).unwrap();
        let written = dirs.fingerprint();
        assert_ne!(before, written);
        scheme(&dirs, "night", r##"{"variant": "dark", "palette": {}}"##);
        assert_ne!(written, dirs.fingerprint());
    }
}
