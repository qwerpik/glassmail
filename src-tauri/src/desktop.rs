//! What the desktop looks like, so glassmail can look like part of it:
//! window rounding and gaps from Hyprland, colours and wallpaper from the
//! current Omarchy theme, the monospace face from fontconfig. Every piece is
//! optional; the interface falls back to its own tokens.

use std::{
    fs,
    io::Cursor,
    path::PathBuf,
    process::Command,
    sync::Mutex,
    time::SystemTime,
};

use base64::Engine;
use serde::Serialize;

const OMARCHY_CURRENT: &str = ".local/state/omarchy/current";
/// The wallpaper is shown blurred, so a small copy is plenty.
const WALLPAPER_WIDTH: u32 = 960;

#[derive(Serialize, Default)]
pub struct Desktop {
    rounding: Option<u32>,
    gap: Option<u32>,
    font: Option<String>,
    palette: Option<Palette>,
    wallpaper: Option<String>,
}

/// CSS colours derived from the theme, with text contrast guaranteed.
#[derive(Serialize)]
pub struct Palette {
    mode: String,
    surface: String,
    surface_raised: String,
    selection: String,
    ink: String,
    ink_strong: String,
    ink_muted: String,
    accent: String,
    on_accent: String,
    accent_ink: String,
    separator: String,
    flag: String,
    danger: String,
    glass_tint: String,
    glass_rim: String,
}

pub fn read() -> Desktop {
    let current = dirs::home_dir().unwrap_or_default().join(OMARCHY_CURRENT);
    Desktop {
        rounding: hypr_option("decoration:rounding").and_then(|v| v["int"].as_u64()).map(|n| n as u32),
        gap: hypr_option("general:gaps_in")
            .and_then(|v| v["css"].as_str().and_then(|s| s.split_whitespace().next()?.parse().ok())),
        font: monospace_family(),
        palette: fs::read_to_string(current.join("theme/colors.toml")).ok().and_then(|t| palette(&t)),
        wallpaper: wallpaper(current.join("background")),
    }
}

fn hypr_option(name: &str) -> Option<serde_json::Value> {
    let out = Command::new("hyprctl").args(["getoption", name, "-j"]).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

fn monospace_family() -> Option<String> {
    let out = Command::new("fc-match").args(["monospace", "-f", "%{family}"]).output().ok()?;
    let family = String::from_utf8(out.stdout).ok()?;
    let first = family.split(',').next()?.trim();
    // Only characters a CSS font-family string can carry safely.
    (!first.is_empty() && first.chars().all(|c| c.is_alphanumeric() || " -_".contains(c))).then(|| first.to_string())
}

// ── Colours ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Rgb(f64, f64, f64);

impl Rgb {
    fn hex(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        if h.len() != 6 {
            return None;
        }
        let n = u32::from_str_radix(h, 16).ok()?;
        Some(Rgb((n >> 16) as f64, ((n >> 8) & 255) as f64, (n & 255) as f64))
    }

    fn css(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0.round() as u8, self.1.round() as u8, self.2.round() as u8)
    }

    fn alpha(self, a: f64) -> String {
        format!("rgba({}, {}, {}, {a})", self.0.round(), self.1.round(), self.2.round())
    }

    /// `t` of the way from self to `other`.
    fn mix(self, other: Rgb, t: f64) -> Rgb {
        Rgb(
            self.0 + (other.0 - self.0) * t,
            self.1 + (other.1 - self.1) * t,
            self.2 + (other.2 - self.2) * t,
        )
    }

    fn luminance(self) -> f64 {
        let ch = |x: f64| {
            let x = x / 255.0;
            if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(self.0) + 0.7152 * ch(self.1) + 0.0722 * ch(self.2)
    }

    fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// Move `fg` towards `toward` until it reaches `min` contrast on every ground.
fn legible(fg: Rgb, grounds: &[Rgb], toward: Rgb, min: f64) -> Rgb {
    (0..=20)
        .map(|i| fg.mix(toward, i as f64 / 20.0))
        .find(|c| grounds.iter().all(|g| c.contrast(*g) >= min))
        .unwrap_or(toward)
}

/// The lightest-weight `ink` blended into `surface` that still reads at 4.5:1.
fn muted(ink: Rgb, grounds: &[Rgb]) -> Rgb {
    (0..=14)
        .rev()
        .map(|i| ink.mix(grounds[0], i as f64 / 20.0))
        .find(|c| grounds.iter().all(|g| c.contrast(*g) >= 4.6))
        .unwrap_or(ink)
}

/// Omarchy's `colors.toml`: flat `key = "#rrggbb"` lines.
fn palette(toml: &str) -> Option<Palette> {
    let get = |key: &str| {
        toml.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    let color = |key: &str| get(key).and_then(|v| Rgb::hex(&v));
    let dark = get("mode").is_none_or(|m| m != "light");
    let (black, white) = (Rgb(0.0, 0.0, 0.0), Rgb(255.0, 255.0, 255.0));
    let extreme = if dark { white } else { black };

    let surface = color("background")?;
    let raised = color("lighter_background").unwrap_or_else(|| surface.mix(extreme, 0.06));
    let selection = color("selection").unwrap_or(raised);
    let grounds = [surface, raised, selection];
    let ink = legible(color("foreground")?, &grounds, extreme, 7.0);
    let ink_strong = color("bright_foreground")
        .filter(|c| c.contrast(surface) > ink.contrast(surface))
        .unwrap_or(ink);
    let accent = color("accent").or_else(|| color("blue"))?;
    // The theme's own background on the accent when it reads, else black or white.
    let on_accent = Some(surface).filter(|s| s.contrast(accent) >= 4.5).unwrap_or_else(|| {
        if black.contrast(accent) >= white.contrast(accent) { black } else { white }
    });
    let tone = |key: &str, fallback: Rgb| legible(color(key).unwrap_or(fallback), &grounds, extreme, 4.5);

    Some(Palette {
        mode: if dark { "dark" } else { "light" }.into(),
        surface: surface.css(),
        surface_raised: raised.css(),
        selection: selection.css(),
        ink: ink.css(),
        ink_strong: ink_strong.css(),
        ink_muted: muted(ink, &grounds).css(),
        accent: accent.css(),
        on_accent: on_accent.css(),
        accent_ink: legible(accent, &grounds, extreme, 4.5).css(),
        separator: ink.alpha(0.1),
        flag: tone("yellow", Rgb(224.0, 175.0, 104.0)).css(),
        danger: tone("red", Rgb(247.0, 118.0, 142.0)).css(),
        glass_tint: surface.alpha(if dark { 0.5 } else { 0.55 }),
        glass_rim: if dark { white.alpha(0.14) } else { white.alpha(0.7) },
    })
}

// ── Wallpaper ────────────────────────────────────────────────────────────

/// The last wallpaper sent, keyed by file and mtime, so the minute-by-minute
/// refresh doesn't re-encode the same picture.
static WALLPAPER: Mutex<Option<(PathBuf, SystemTime, String)>> = Mutex::new(None);

fn wallpaper(link: PathBuf) -> Option<String> {
    let path = fs::canonicalize(link).ok()?;
    let modified = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    let mut cache = WALLPAPER.lock().ok()?;
    if let Some((p, m, url)) = cache.as_ref()
        && *p == path
        && *m == modified
    {
        return Some(url.clone());
    }
    let img = image::open(&path).ok()?;
    let small = img.thumbnail(WALLPAPER_WIDTH, WALLPAPER_WIDTH).to_rgb8();
    let mut jpeg = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 72).encode_image(&small).ok()?;
    let url = format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg.into_inner()));
    *cache = Some((path, modified, url.clone()));
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKYO_NIGHT: &str = r##"mode = "dark"
accent = "#7aa2f7"
selection = "#292e42"
background = "#1a1b26"
lighter_background = "#24283b"
foreground = "#a9b1d6"
bright_foreground = "#c0caf5"
red = "#f7768e"
yellow = "#e0af68""##;

    #[test]
    fn theme_text_stays_legible() {
        let p = palette(TOKYO_NIGHT).unwrap();
        let grounds = [&p.surface, &p.surface_raised, &p.selection].map(|c| Rgb::hex(c).unwrap());
        for (name, fg, min) in [("ink", &p.ink, 7.0), ("ink_muted", &p.ink_muted, 4.5), ("accent_ink", &p.accent_ink, 4.5)] {
            let fg = Rgb::hex(fg).unwrap();
            for g in grounds {
                assert!(fg.contrast(g) >= min, "{name} {} on {} is {:.2}", fg.css(), g.css(), fg.contrast(g));
            }
        }
        let accent = Rgb::hex(&p.accent).unwrap();
        assert!(Rgb::hex(&p.on_accent).unwrap().contrast(accent) >= 4.5);
    }

    /// What this machine reports: `cargo test -- --ignored --nocapture desktop`.
    #[test]
    #[ignore]
    fn reads_this_desktop() {
        let d = read();
        println!("rounding {:?} gap {:?} font {:?} wallpaper {:?} KB", d.rounding, d.gap, d.font, d.wallpaper.map(|w| w.len() / 1024));
        if let Some(p) = d.palette {
            println!("mode {} surface {} ink {} muted {} accent {} on-accent {}", p.mode, p.surface, p.ink, p.ink_muted, p.accent, p.on_accent);
        }
    }
}
