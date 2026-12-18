//! Quick settings panel: toggles and sliders backed by [`Settings`], with the
//! interactions between them (for example airplane mode).

use rustnt_settings::{SettingValue, Settings};

use crate::error::ShellError;

const TOGGLES: [(&str, &str); 5] = [
    ("quick.wifi", "Wi-Fi"),
    ("quick.bluetooth", "Bluetooth"),
    ("quick.airplane", "Airplane mode"),
    ("quick.night_light", "Night light"),
    ("notifications.do_not_disturb", "Do not disturb"),
];

const SLIDERS: [(&str, &str); 2] = [
    ("quick.volume", "Volume"),
    ("quick.brightness", "Brightness"),
];

/// One control in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tile {
    /// An on/off button.
    Toggle {
        /// Setting key.
        key: &'static str,
        /// Label shown on the tile.
        label: &'static str,
        /// Current state.
        on: bool,
    },
    /// A slider.
    Slider {
        /// Setting key.
        key: &'static str,
        /// Label shown next to the slider.
        label: &'static str,
        /// Current value.
        value: i64,
        /// Smallest value.
        min: i64,
        /// Largest value.
        max: i64,
    },
}

/// The panel contents in display order: toggles first, then sliders.
pub fn tiles(settings: &Settings) -> Vec<Tile> {
    let toggles = TOGGLES.iter().map(|(key, label)| Tile::Toggle {
        key,
        label,
        on: settings.get_bool(key).unwrap_or(false),
    });
    let sliders = SLIDERS.iter().map(|(key, label)| {
        let (min, max) = settings.range(key).unwrap_or((0, 100));
        Tile::Slider {
            key,
            label,
            value: settings.get_int(key).unwrap_or(min),
            min,
            max,
        }
    });
    toggles.chain(sliders).collect()
}

/// Flips a toggle and returns its new state.
///
/// - Turning airplane mode on turns Wi-Fi and Bluetooth off.
/// - Turning Wi-Fi or Bluetooth on while airplane mode is on turns airplane
///   mode off.
pub fn toggle(settings: &mut Settings, key: &str) -> Result<bool, ShellError> {
    if !TOGGLES.iter().any(|(toggle_key, _)| *toggle_key == key) {
        return Err(ShellError::UnsupportedKey(key.to_string()));
    }
    let now_on = settings.toggle(key)?;
    match key {
        "quick.airplane" if now_on => {
            settings.set("quick.wifi", SettingValue::Bool(false))?;
            settings.set("quick.bluetooth", SettingValue::Bool(false))?;
        }
        "quick.wifi" | "quick.bluetooth" if now_on => {
            settings.set("quick.airplane", SettingValue::Bool(false))?;
        }
        _ => {}
    }
    Ok(now_on)
}

/// Sets a slider. Out-of-range values are clamped, as a dragged slider would
/// be. Returns the value that was stored.
pub fn set_slider(settings: &mut Settings, key: &str, value: i64) -> Result<i64, ShellError> {
    if !SLIDERS.iter().any(|(slider_key, _)| *slider_key == key) {
        return Err(ShellError::UnsupportedKey(key.to_string()));
    }
    let (min, max) = settings.range(key).unwrap_or((0, 100));
    let clamped = value.clamp(min, max);
    settings.set(key, SettingValue::Int(clamped))?;
    Ok(clamped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_reflect_settings() {
        let settings = Settings::with_defaults();
        let tiles = tiles(&settings);
        assert_eq!(tiles.len(), TOGGLES.len() + SLIDERS.len());
        assert_eq!(
            tiles[0],
            Tile::Toggle {
                key: "quick.wifi",
                label: "Wi-Fi",
                on: true
            }
        );
        assert_eq!(
            tiles[TOGGLES.len()],
            Tile::Slider {
                key: "quick.volume",
                label: "Volume",
                value: 50,
                min: 0,
                max: 100
            }
        );
        assert!(matches!(
            tiles.last(),
            Some(Tile::Slider {
                key: "quick.brightness",
                min: 5,
                ..
            })
        ));
    }

    #[test]
    fn toggling_updates_the_setting() {
        let mut settings = Settings::with_defaults();
        assert!(toggle(&mut settings, "quick.night_light").expect("toggle"));
        assert_eq!(settings.get_bool("quick.night_light"), Some(true));
        assert!(!toggle(&mut settings, "quick.night_light").expect("toggle"));
        assert!(toggle(&mut settings, "notifications.do_not_disturb").expect("toggle"));
    }

    #[test]
    fn airplane_mode_turns_radios_off_and_back_on_clears_it() {
        let mut settings = Settings::with_defaults();
        settings
            .set("quick.bluetooth", SettingValue::Bool(true))
            .expect("set");

        assert!(toggle(&mut settings, "quick.airplane").expect("airplane on"));
        assert_eq!(settings.get_bool("quick.wifi"), Some(false));
        assert_eq!(settings.get_bool("quick.bluetooth"), Some(false));

        assert!(toggle(&mut settings, "quick.wifi").expect("wifi on"));
        assert_eq!(
            settings.get_bool("quick.airplane"),
            Some(false),
            "enabling a radio ends airplane mode"
        );

        // Airplane mode switched on again has turned Wi-Fi off; toggling it
        // back on is reported as on.
        assert!(toggle(&mut settings, "quick.airplane").expect("airplane on"));
        assert_eq!(settings.get_bool("quick.wifi"), Some(false));
    }

    #[test]
    fn sliders_clamp_to_their_range() {
        let mut settings = Settings::with_defaults();
        assert_eq!(
            set_slider(&mut settings, "quick.volume", 70).expect("set"),
            70
        );
        assert_eq!(
            set_slider(&mut settings, "quick.volume", 500).expect("set"),
            100
        );
        assert_eq!(
            set_slider(&mut settings, "quick.volume", -5).expect("set"),
            0
        );
        assert_eq!(
            set_slider(&mut settings, "quick.brightness", 0).expect("set"),
            5
        );
        assert_eq!(settings.get_int("quick.brightness"), Some(5));
    }

    #[test]
    fn rejects_keys_that_are_not_quick_settings() {
        let mut settings = Settings::with_defaults();
        assert!(matches!(
            toggle(&mut settings, "dock.enabled"),
            Err(ShellError::UnsupportedKey(_))
        ));
        assert!(matches!(
            set_slider(&mut settings, "dock.size", 40),
            Err(ShellError::UnsupportedKey(_))
        ));
        assert!(matches!(
            toggle(&mut settings, "nope"),
            Err(ShellError::UnsupportedKey(_))
        ));
    }
}
