//! What the desktop looks like, so glassmail can match it: the current Omarchy
//! theme's accent seeds a Material 3 colour scheme (dynamic colour), and its
//! mode says light or dark. Without a theme glassmail uses its own seed.

use std::collections::BTreeMap;

use material_colors::{
    blend::harmonize,
    color::Rgb,
    dynamic_color::{SpecVersion, Variant},
    hct::Hct,
    palette::TonalPalette,
    scheme::Scheme,
    theme::{ColorGroup, CustomColor, CustomColorGroup, ThemeBuilder},
};
use serde::Serialize;

/// glassmail's own seed: the sea green it always had.
const SEED: u32 = 0x08655a;
/// The flag's colour before it's harmonised with the seed.
const FLAG: u32 = 0xe0a030;
/// The extra colours for senders and folders, harmonised with the seed:
/// blue, amber, green, orange, rose, pink, violet, teal (`--hue-0` … `--hue-7`).
const HUES: [u32; 8] = [0x4a8ff0, 0xf2c230, 0x3dba6f, 0xf08a3c, 0xe94f64, 0xe66ac0, 0x9a6cf0, 0x20b2aa];

#[derive(Serialize)]
pub struct Desktop {
    /// "dark" or "light" when the theme says; otherwise the system preference rules.
    mode: Option<String>,
    /// Whether the colours come from the desktop theme.
    themed: bool,
    /// Material colour roles (`on_primary_container`) to CSS colours.
    light: BTreeMap<String, String>,
    dark: BTreeMap<String, String>,
}

pub fn read() -> Desktop {
    #[cfg(target_os = "linux")]
    {
        let theme = dirs::home_dir().and_then(|h| std::fs::read_to_string(h.join(".local/state/omarchy/current/theme/colors.toml")).ok());
        from_theme(theme.as_deref())
    }
    #[cfg(not(target_os = "linux"))]
    from_theme(None)
}

fn from_theme(toml: Option<&str>) -> Desktop {
    let get = |key: &str| {
        toml?.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    let color = |key: &str| get(key).and_then(|v| hex(&v));
    let accent = color("accent").or_else(|| color("blue"));
    let flag = color("yellow").unwrap_or(Rgb::from_u32(FLAG));
    let (light, dark) = schemes(accent.unwrap_or(Rgb::from_u32(SEED)), flag);
    Desktop {
        mode: get("mode").map(|m| if m == "light" { "light" } else { "dark" }.to_string()),
        themed: accent.is_some(),
        light,
        dark,
    }
}

fn hex(s: &str) -> Option<Rgb> {
    let h = s.trim().trim_start_matches('#');
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok().map(Rgb::from_u32)).flatten()
}

fn css(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red, c.green, c.blue)
}

/// Light and dark roles from one seed. The Expressive variant turns the
/// secondary and tertiary hues away from the seed, for three colours instead of one.
fn schemes(seed: Rgb, flag: Rgb) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let theme = ThemeBuilder::with_source(seed).variant(Variant::Expressive).spec_version(SpecVersion::Spec2025).build();
    let flag = CustomColorGroup::new(seed, CustomColor { value: flag, blend: true });
    let roles = |s: &Scheme, group: &ColorGroup| {
        [
            ("primary", s.primary),
            ("on_primary", s.on_primary),
            ("primary_container", s.primary_container),
            ("on_primary_container", s.on_primary_container),
            ("inverse_primary", s.inverse_primary),
            ("secondary", s.secondary),
            ("on_secondary", s.on_secondary),
            ("secondary_container", s.secondary_container),
            ("on_secondary_container", s.on_secondary_container),
            ("tertiary", s.tertiary),
            ("on_tertiary", s.on_tertiary),
            ("tertiary_container", s.tertiary_container),
            ("on_tertiary_container", s.on_tertiary_container),
            ("error", s.error),
            ("on_error", s.on_error),
            ("error_container", s.error_container),
            ("on_error_container", s.on_error_container),
            ("surface", s.surface),
            ("surface_dim", s.surface_dim),
            ("surface_bright", s.surface_bright),
            ("surface_container_lowest", s.surface_container_lowest),
            ("surface_container_low", s.surface_container_low),
            ("surface_container", s.surface_container),
            ("surface_container_high", s.surface_container_high),
            ("surface_container_highest", s.surface_container_highest),
            ("on_surface", s.on_surface),
            ("on_surface_variant", s.on_surface_variant),
            ("outline", s.outline),
            ("outline_variant", s.outline_variant),
            ("inverse_surface", s.inverse_surface),
            ("inverse_on_surface", s.inverse_on_surface),
            ("scrim", s.scrim),
            ("shadow", s.shadow),
            ("flag", group.color),
            ("flag_container", group.color_container),
            ("on_flag_container", group.on_color_container),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), css(v)))
        .collect::<BTreeMap<_, _>>()
    };
    let (mut light, mut dark) = (roles(&theme.schemes.light, &flag.light), roles(&theme.schemes.dark, &flag.dark));
    // Pastel shapes with deep ink on them, in both modes.
    for (i, hue) in HUES.into_iter().enumerate() {
        let tones = TonalPalette::of(Hct::new(harmonize(Rgb::from_u32(hue), seed)).get_hue(), 48.0);
        light.insert(format!("hue_{i}"), css(tones.tone(88)));
        light.insert(format!("on_hue_{i}"), css(tones.tone(10)));
        dark.insert(format!("hue_{i}"), css(tones.tone(80)));
        dark.insert(format!("on_hue_{i}"), css(tones.tone(10)));
    }
    (light, dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKYO_NIGHT: &str = r##"mode = "dark"
accent = "#7aa2f7"
background = "#1a1b26"
foreground = "#a9b1d6"
yellow = "#e0af68""##;

    fn contrast(a: &str, b: &str) -> f64 {
        let lum = |s: &str| {
            let c = hex(s).unwrap();
            let ch = |x: u8| {
                let x = x as f64 / 255.0;
                if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(c.red) + 0.7152 * ch(c.green) + 0.0722 * ch(c.blue)
        };
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_theme_accent_seeds_the_scheme() {
        let d = from_theme(Some(TOKYO_NIGHT));
        assert!(d.themed);
        assert_eq!(d.mode.as_deref(), Some("dark"));
        assert_eq!(d.dark.len(), d.light.len());
        for scheme in [&d.light, &d.dark] {
            for (fg, bg, min) in [
                ("on_surface", "surface", 7.0),
                ("on_surface_variant", "surface_container_high", 4.5),
                ("on_primary", "primary", 4.5),
                ("on_primary_container", "primary_container", 4.5),
                ("on_secondary_container", "secondary_container", 4.5),
                ("inverse_on_surface", "inverse_surface", 4.5),
                ("on_flag_container", "flag_container", 4.5),
                ("on_hue_0", "hue_0", 7.0),
                ("on_hue_1", "hue_1", 7.0),
                ("on_hue_4", "hue_4", 7.0),
                ("on_hue_6", "hue_6", 7.0),
            ] {
                let c = contrast(&scheme[fg], &scheme[bg]);
                assert!(c >= min, "{fg} on {bg} is {c:.2}");
            }
        }
    }

    #[test]
    fn no_theme_uses_our_own_seed() {
        let d = from_theme(None);
        assert!(!d.themed);
        assert_eq!(d.mode, None);
        assert_eq!(d.light, from_theme(Some("mode = \"light\"")).light);
    }

    /// The fallback colours in styles/tokens.css:
    /// `cargo test -p glassmail -- --ignored --nocapture fallback_css`.
    #[test]
    #[ignore]
    fn fallback_css() {
        let d = from_theme(None);
        let decl = |m: &BTreeMap<String, String>| {
            m.iter().map(|(k, v)| format!("--{}: {v};", k.replace('_', "-"))).collect::<Vec<_>>().join(" ")
        };
        println!(":root, [data-theme=\"light\"] {{ color-scheme: light; {} }}", decl(&d.light));
        println!("[data-theme=\"dark\"] {{ color-scheme: dark; {} }}", decl(&d.dark));
        println!(
            "@media (prefers-color-scheme: dark) {{ :root:not([data-theme=\"light\"]) {{ color-scheme: dark; {} }} }}",
            decl(&d.dark)
        );
    }

    /// What this machine reports: `cargo test -p glassmail -- --ignored --nocapture this_desktop`.
    #[test]
    #[ignore]
    fn this_desktop() {
        let d = read();
        println!("mode {:?} themed {} primary {} / {}", d.mode, d.themed, d.dark["primary"], d.light["primary"]);
    }
}
