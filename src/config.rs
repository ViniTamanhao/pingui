use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::animation::Physics;

pub const EXAMPLE: &str = include_str!("../docs/config.example.toml");

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub focus_ring: Ring,
    pub animation: Animation,
    pub scrim: Scrim,
    pub layout: Layout,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ring {
    pub enabled: bool,
    pub width: f64,
    pub corner_radius: f64,
    pub color: Color,
    pub gradient: Option<[Color; 2]>,
    pub glow_radius: f64,
    pub glow_opacity: f64,
    pub settle_behavior: SettleBehavior,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            enabled: true,
            width: 3.,
            corner_radius: 10.,
            color: Color([125, 211, 252, 255]),
            gradient: None,
            glow_radius: 9.,
            glow_opacity: 0.24,
            settle_behavior: SettleBehavior::StayVisible,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettleBehavior {
    StayVisible,
    FadeOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub [u8; 4]);

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = String::deserialize(deserializer)?;
        let hex = input.as_bytes();
        if !matches!(hex.len(), 7 | 9)
            || hex[0] != b'#'
            || !hex[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Err(serde::de::Error::custom("expected #RRGGBB or #RRGGBBAA"));
        }
        let mut rgba = [255; 4];
        for (channel, byte) in rgba.iter_mut().zip((1..hex.len()).step_by(2)) {
            *channel =
                u8::from_str_radix(&input[byte..byte + 2], 16).map_err(serde::de::Error::custom)?;
        }
        Ok(Self(rgba))
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Animation {
    pub stiffness: f64,
    pub damping_ratio: f64,
    pub epsilon: f64,
    pub max_duration_ms: u64,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            stiffness: 420.,
            damping_ratio: 0.9,
            epsilon: 0.15,
            max_duration_ms: 700,
        }
    }
}

impl Animation {
    pub fn physics(&self) -> Physics {
        Physics {
            stiffness: self.stiffness,
            damping_ratio: self.damping_ratio,
            epsilon: self.epsilon,
            max_duration: self.max_duration_ms as f64 / 1000.,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scrim {
    pub enabled: bool,
    pub dim_opacity: f64,
    pub fade_ms: u64,
}

impl Default for Scrim {
    fn default() -> Self {
        Self {
            enabled: false,
            dim_opacity: 0.15,
            fade_ms: 150,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    pub gaps: f64,
    #[serde(alias = "outer_gaps")]
    pub struts: Struts,
    pub center_focused_column: CenterFocusedColumn,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            gaps: 16.,
            struts: Struts::default(),
            center_focused_column: CenterFocusedColumn::Never,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Struts {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CenterFocusedColumn {
    Never,
    Always,
    OnOverflow,
}

pub fn path() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("could not determine home directory")?
        .join(".config/pingui/config.toml"))
}

pub fn init(path: &Path) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?
        .write_all(EXAMPLE.as_bytes())?;
    Ok(())
}

pub fn load(path: &Path, explicit: bool) -> Result<Config> {
    match fs::read_to_string(path) {
        Ok(contents) => parse(&contents).with_context(|| format!("reading {}", path.display())),
        Err(error) if !explicit && error.kind() == ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn parse(contents: &str) -> Result<Config> {
    let config: Config = toml::from_str(contents)?;
    let ring = &config.focus_ring;
    let anim = &config.animation;
    let scrim = &config.scrim;
    for (key, value, min, max) in [
        ("focus_ring.width", ring.width, 0.25, 64.),
        ("focus_ring.corner_radius", ring.corner_radius, 0., 256.),
        ("focus_ring.glow_radius", ring.glow_radius, 0., 64.),
        ("focus_ring.glow_opacity", ring.glow_opacity, 0., 1.),
        ("animation.stiffness", anim.stiffness, 1., 10_000.),
        ("animation.damping_ratio", anim.damping_ratio, 0.05, 4.),
        ("animation.epsilon", anim.epsilon, 0.001, 2.),
        ("scrim.dim_opacity", scrim.dim_opacity, 0., 1.),
        ("layout.gaps", config.layout.gaps, 0., 4096.),
        ("layout.struts.top", config.layout.struts.top, 0., 4096.),
        (
            "layout.struts.bottom",
            config.layout.struts.bottom,
            0.,
            4096.,
        ),
        ("layout.struts.left", config.layout.struts.left, 0., 4096.),
        ("layout.struts.right", config.layout.struts.right, 0., 4096.),
    ] {
        if !(min..=max).contains(&value) {
            bail!("{key} must be between {min} and {max}");
        }
    }
    ensure!(
        (1..=5000).contains(&anim.max_duration_ms),
        "animation.max_duration_ms must be 1–5000"
    );
    ensure!(
        (1..=5000).contains(&scrim.fade_ms),
        "scrim.fade_ms must be 1–5000"
    );
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_comments_and_gradients() {
        let config = parse(EXAMPLE).expect("valid example");
        assert_eq!(config.focus_ring.color, Config::default().focus_ring.color);
        assert!(!config.scrim.enabled);
        let config =
            parse("[focus_ring]\ngradient = ['#ffffff', '#00000080']").expect("valid gradient");
        assert_eq!(
            config.focus_ring.gradient.map(|colors| colors[1]),
            Some(Color([0, 0, 0, 128]))
        );
    }

    #[test]
    fn rejects_invalid_values() {
        for text in [
            "[scrim]\ndim_opacity = 1.5",
            "[animation]\nstiffness = nan",
            "[focus_ring]\ncolor = '#ééé'",
            "[focus_ring]\nunknown = true",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
}
