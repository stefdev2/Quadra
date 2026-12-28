use crate::backend::themes;
use crate::state::{AppState, Theme};
use anyhow::{Context, Result, anyhow};
use gtk::{gdk::RGBA, glib};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const THEME_EXTENSION: &str = "quadratheme";

#[allow(dead_code)]
const ANIMATION_COLOURS: usize = 3;

pub fn animation_folder() -> PathBuf {
    glib::user_config_dir().join("quadra").join("animations")
}

pub fn animation_names() -> Vec<String> {
    let mut names = vec![
        "none".to_owned(),
        "aurora".to_owned(),
        "waves".to_owned(),
        "embers".to_owned(),
        "leaves".to_owned(),
        "scanlines".to_owned(),
        "facets".to_owned(),
    ];
    if let Ok(entries) = fs::read_dir(animation_folder()) {
        for entry in entries.flatten() {
            if let Some(extension) = entry.path().extension() {
                if extension.eq_ignore_ascii_case("glsl") {
                    if let Some(stem) = entry.path().file_stem() {
                        names.push(stem.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Writes a new background animation shader to Quadra's animations folder so
/// themes can pick it with `--animation: <name>`.
pub fn create_animation(name: &str, code: &str) -> Result<()> {
    let kept: String = name
        .chars()
        .filter(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_')
        })
        .collect();
    let trimmed = kept.trim_matches(|c| c == '-' || c == '_');
    if trimmed.is_empty() || trimmed.len() > 40 {
        anyhow::bail!("Use a plain lowercase name up to 40 characters long.");
    }
    fs::create_dir_all(animation_folder())
        .with_context(|| "Couldn't make Quadra's animations folder")?;
    let path = animation_folder().join(format!("{name}.glsl"));
    if path.exists() {
        anyhow::bail!("An animation called \"{name}\" already exists.");
    }
    fs::write(&path, code).with_context(|| format!("Couldn't write {}", path.display()))
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl From<RGBA> for Rgba {
    fn from(color: RGBA) -> Self {
        Rgba(color.red(), color.green(), color.blue(), color.alpha())
    }
}

impl From<Rgba> for RGBA {
    fn from(color: Rgba) -> Self {
        RGBA::new(color.0, color.1, color.2, color.3)
    }
}

impl Rgba {
    pub fn css(&self) -> String {
        format!(
            "rgba({}, {}, {}, {:.3})",
            (self.0 * 255.0).round(),
            (self.1 * 255.0).round(),
            (self.2 * 255.0).round(),
            self.3
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeMaker {
    pub name: String,
    pub window: Rgba,
    pub card: Rgba,
    pub border: Rgba,
    pub strong_border: Rgba,
    pub shade: Rgba,
    pub text: Rgba,
    pub dimmed: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub accent_text: Rgba,
    pub raised: Rgba,
    pub hovered: Rgba,
    pub pressed: Rgba,
    pub field: Rgba,
    pub dialog: Rgba,
    pub title_bar: Rgba,
    pub destructive: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub radius: f32,
    pub font: String,
    pub background: String,
    pub animation: String,
    pub animation_colors: Vec<Rgba>,
}

impl Default for ThemeMaker {
    fn default() -> Self {
        let dark = Rgba(0.12, 0.12, 0.14, 1.0);
        let card = Rgba(0.20, 0.20, 0.23, 1.0);
        let text = Rgba(0.95, 0.95, 0.97, 1.0);
        let accent = Rgba(0.21, 0.52, 0.89, 1.0);
        Self {
            name: "My theme".to_owned(),
            window: dark,
            card,
            border: Rgba(0.35, 0.35, 0.40, 1.0),
            strong_border: Rgba(0.50, 0.50, 0.55, 1.0),
            shade: Rgba(0.05, 0.05, 0.08, 1.0),
            text,
            dimmed: Rgba(0.60, 0.60, 0.65, 1.0),
            accent,
            on_accent: Rgba(0.08, 0.20, 0.35, 1.0),
            accent_text: Rgba(0.70, 0.85, 1.00, 1.0),
            raised: Rgba(1.0, 1.0, 1.0, 0.08),
            hovered: Rgba(1.0, 1.0, 1.0, 0.12),
            pressed: Rgba(1.0, 1.0, 1.0, 0.18),
            field: Rgba(0.16, 0.16, 0.19, 1.0),
            dialog: Rgba(0.17, 0.17, 0.20, 1.0),
            title_bar: dark,
            destructive: Rgba(0.90, 0.20, 0.20, 1.0),
            success: Rgba(0.30, 0.80, 0.40, 1.0),
            warning: Rgba(0.95, 0.70, 0.10, 1.0),
            radius: 10.0,
            font: String::new(),
            background: String::new(),
            animation: "aurora".to_owned(),
            animation_colors: vec![accent, text, Rgba(0.90, 0.90, 0.95, 1.0)],
        }
    }
}

fn colours(maker: &ThemeMaker) -> Vec<(&str, Rgba)> {
    vec![
        ("window", maker.window),
        ("card", maker.card),
        ("border", maker.border),
        ("strong-border", maker.strong_border),
        ("text", maker.text),
        ("dimmed", maker.dimmed),
        ("accent", maker.accent),
        ("on-accent", maker.on_accent),
        ("accent-text", maker.accent_text),
        ("raised", maker.raised),
        ("hovered", maker.hovered),
        ("pressed", maker.pressed),
        ("field", maker.field),
        ("dialog", maker.dialog),
        ("shade", maker.shade),
        ("title-bar", maker.title_bar),
        ("destructive", maker.destructive),
        ("success", maker.success),
        ("warning", maker.warning),
    ]
}

pub fn css(maker: &ThemeMaker) -> String {
    let mut out = String::from(":root {\n");
    if !maker.name.is_empty() {
        out.push_str(&format!("  --name: \"{}\";\n", maker.name));
    }
    for (property, color) in colours(maker) {
        out.push_str(&format!("  --{property}: {};\n", color.css()));
    }
    if maker.radius > 0.0 {
        out.push_str(&format!("  --radius: {}px;\n", maker.radius));
    }
    if !maker.font.is_empty() {
        out.push_str(&format!("  --font: \"{}\";\n", maker.font));
    }
    if !maker.background.is_empty() {
        out.push_str(&format!("  --background: {};\n", maker.background));
    }
    if maker.animation != "none" {
        out.push_str(&format!("  --animation: {};\n", maker.animation));
        if !maker.animation_colors.is_empty() {
            let list = maker
                .animation_colors
                .iter()
                .map(|color| color.css())
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("  --animation-colors: {list};\n"));
        }
    }
    out.push('}');
    out
}

fn sanitize_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|character| {
            *character != '"'
                && *character != ';'
                && *character != '{'
                && *character != '}'
                && !character.is_control()
        })
        .collect();
    let trimmed = kept.trim();
    if trimmed.is_empty() {
        "My theme".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn apply(state: &AppState, maker: &ThemeMaker) -> Result<()> {
    let base_name = sanitize_name(&maker.name);
    let name = unique_theme_name(&base_name);
    let mut maker = maker.clone();
    maker.name = name.clone();
    let sheet = css(&maker);
    let file = themes::folder().join(format!("{name}.css"));
    fs::create_dir_all(themes::folder()).with_context(|| "Couldn't make Quadra's themes folder")?;
    fs::write(&file, &sheet).with_context(|| format!("Couldn't write {}", file.display()))?;
    themes::parse_theme(&name, &sheet)
        .map_err(|problem| anyhow!("The theme \"{name}\" couldn't be used: {problem}"))?;
    themes::load(state);
    state.set_theme(Theme::Imported);
    state.set_imported_theme(name);
    Ok(())
}

fn unique_theme_name(base_name: &str) -> String {
    let folder = themes::folder();
    let mut name = base_name.to_owned();
    let mut counter = 1;
    while folder.join(format!("{name}.css")).exists() {
        name = format!("{} ({counter})", base_name);
        counter += 1;
    }
    name
}

pub fn export(maker: &ThemeMaker, path: &Path) -> Result<()> {
    let json = serde_json::to_string_pretty(maker).with_context(|| "Couldn't encode the theme")?;
    fs::write(path, json).with_context(|| format!("Couldn't write {}", path.display()))
}

#[allow(dead_code)]
pub fn import(path: &Path) -> Result<ThemeMaker> {
    let json =
        fs::read_to_string(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    let mut maker: ThemeMaker = serde_json::from_str(&json)
        .with_context(|| format!("{} isn't a valid .quadratheme file", path.display()))?;
    while maker.animation_colors.len() < ANIMATION_COLOURS {
        maker.animation_colors.push(Rgba(0.9, 0.9, 0.95, 1.0));
    }
    maker.animation_colors.truncate(ANIMATION_COLOURS);
    Ok(maker)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maker() -> ThemeMaker {
        ThemeMaker {
            name: "Test theme".to_owned(),
            window: Rgba(0.12, 0.12, 0.14, 1.0),
            card: Rgba(0.20, 0.20, 0.23, 1.0),
            border: Rgba(0.35, 0.35, 0.40, 1.0),
            strong_border: Rgba(0.50, 0.50, 0.55, 1.0),
            shade: Rgba(0.05, 0.05, 0.08, 1.0),
            text: Rgba(0.95, 0.95, 0.97, 1.0),
            dimmed: Rgba(0.60, 0.60, 0.65, 1.0),
            accent: Rgba(0.21, 0.52, 0.89, 1.0),
            on_accent: Rgba(0.08, 0.20, 0.35, 1.0),
            accent_text: Rgba(0.70, 0.85, 1.00, 1.0),
            raised: Rgba(1.0, 1.0, 1.0, 0.08),
            hovered: Rgba(1.0, 1.0, 1.0, 0.12),
            pressed: Rgba(1.0, 1.0, 1.0, 0.18),
            field: Rgba(0.16, 0.16, 0.19, 1.0),
            dialog: Rgba(0.17, 0.17, 0.20, 1.0),
            title_bar: Rgba(0.12, 0.12, 0.14, 1.0),
            destructive: Rgba(0.90, 0.20, 0.20, 1.0),
            success: Rgba(0.30, 0.80, 0.40, 1.0),
            warning: Rgba(0.95, 0.70, 0.10, 1.0),
            radius: 10.0,
            font: "Inter".to_owned(),
            background: "linear-gradient(135deg, #2b1552, #140d24)".to_owned(),
            animation: "aurora".to_owned(),
            animation_colors: vec![
                Rgba(0.21, 0.52, 0.89, 1.0),
                Rgba(0.95, 0.95, 0.97, 1.0),
                Rgba(0.90, 0.90, 0.95, 1.0),
            ],
        }
    }

    #[test]
    fn css_contains_all_edited_properties() {
        let sheet = css(&maker());
        assert!(sheet.starts_with(":root {\n"));
        assert!(sheet.ends_with('}'));
        assert!(sheet.contains("--name: \"Test theme\";"));
        assert!(sheet.contains("--window: rgba(31, 31, 36, 1.000);"));
        assert!(sheet.contains("--radius: 10px;"));
        assert!(sheet.contains("--font: \"Inter\";"));
        assert!(sheet.contains("--background: linear-gradient(135deg, #2b1552, #140d24);"));
        assert!(sheet.contains("--animation: aurora;"));
        assert!(sheet.contains("--animation-colors: rgba(54, 133, 227, 1.000),"));
    }

    #[test]
    fn none_animation_writes_no_animation_properties() {
        let mut theme = maker();
        theme.animation = "none".to_owned();
        let sheet = css(&theme);
        assert!(!sheet.contains("--animation"));
        assert!(!sheet.contains("--animation-colors"));
    }

    #[test]
    fn export_and_import_are_a_roundtrip() {
        let theme = maker();
        let path = std::env::temp_dir().join("theme-maker-test.quadratheme");
        export(&theme, &path).unwrap();
        let imported = import(&path).unwrap();
        assert_eq!(imported, theme);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn import_pads_missing_animation_colours() {
        let mut theme = maker();
        theme.animation_colors = vec![Rgba(1.0, 0.0, 0.0, 1.0)];
        let path = std::env::temp_dir().join("theme-maker-pad.quadratheme");
        export(&theme, &path).unwrap();
        let imported = import(&path).unwrap();
        assert_eq!(imported.animation_colors.len(), ANIMATION_COLOURS);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn animation_names_contains_bundled_animations() {
        let names = animation_names();
        assert!(names.contains(&"none".to_owned()));
        assert!(names.contains(&"aurora".to_owned()));
        assert!(names.contains(&"waves".to_owned()));
        assert!(!names.iter().any(|name| name.is_empty()));
    }

    #[test]
    fn create_animation_rejects_bad_names() {
        assert!(create_animation("", "void mainImage() {}").is_err());
        assert!(create_animation("   ", "void mainImage() {}").is_err());
        assert!(
            create_animation(
                "way-too-long-name-that-exceeds-the-forty-character-limit",
                "x"
            )
            .is_err()
        );
        assert!(create_animation("my-wave", "void mainImage() {}").is_ok());
        let _ = std::fs::remove_file(animation_folder().join("my-wave.glsl"));
    }

    #[test]
    fn create_animation_writes_file_and_appears_in_names() {
        let name = "theme-maker-test-anim";
        let path = animation_folder().join(format!("{name}.glsl"));
        let _ = std::fs::remove_file(&path);
        assert!(create_animation(name, "void mainImage() {}").is_ok());
        assert!(animation_names().iter().any(|n| n == name));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn create_animation_rejects_duplicate() {
        let name = "theme-maker-test-dup";
        let path = animation_folder().join(format!("{name}.glsl"));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::write(&path, "void mainImage() {}");
        assert!(create_animation(name, "void mainImage() {}").is_err());
        let _ = std::fs::remove_file(&path);
    }
}
