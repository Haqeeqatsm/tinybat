//! Things the user can switch: which devices are hidden, whether low-battery alerts are
//! on, and what the tray icons show. The pure parts are tested everywhere; the registry
//! is only touched on Windows.

use std::sync::Mutex;

static HIDDEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static ALERTS: Mutex<bool> = Mutex::new(true);
static STYLE: Mutex<Style> = Mutex::new(Style::Flip);
static BAR: Mutex<bool> = Mutex::new(true);
static BAR_LIGHT: Mutex<bool> = Mutex::new(false);

/// What a tray icon shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// the device picture, filled like a gauge
    Picture,
    /// the percentage as big digits
    Number,
    /// flips between the two every few seconds
    Flip,
}

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Style::Picture => "picture",
            Style::Number => "number",
            Style::Flip => "flip",
        }
    }

    pub fn parse(s: &str) -> Style {
        match s.trim() {
            "picture" | "gauge" => Style::Picture,
            "number" => Style::Number,
            _ => Style::Flip,
        }
    }
}

pub fn parse_hidden(s: &str) -> Vec<String> {
    s.split('\n')
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn join_hidden(v: &[String]) -> String {
    v.join("\n")
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_hidden(id: &str) -> bool {
    lock(&HIDDEN).iter().any(|h| h == id)
}

pub fn alerts_on() -> bool {
    *lock(&ALERTS)
}

pub fn style() -> Style {
    *lock(&STYLE)
}

/// true = the bar inside the taskbar; false = one square tray icon per device.
pub fn bar_mode() -> bool {
    *lock(&BAR)
}

/// true = light bar (black name, white outline); false = dark bar (white name, black outline).
pub fn bar_light() -> bool {
    *lock(&BAR_LIGHT)
}

#[cfg(windows)]
pub fn load() {
    *lock(&HIDDEN) = crate::ui::reg_get("hidden").map(|s| parse_hidden(&s)).unwrap_or_default();
    *lock(&ALERTS) = crate::ui::reg_get("alerts").map(|s| s != "0").unwrap_or(true);
    *lock(&STYLE) = crate::ui::reg_get("style").map(|s| Style::parse(&s)).unwrap_or(Style::Flip);
    *lock(&BAR) = crate::ui::reg_get("display").map(|s| s != "icons").unwrap_or(true);
    *lock(&BAR_LIGHT) = match crate::ui::reg_get("bartheme") {
        Some(s) => s == "light",
        None => crate::ui::taskbar_is_light(),
    };
}

#[cfg(windows)]
pub fn set_bar_mode(on: bool) {
    *lock(&BAR) = on;
    crate::ui::reg_set("display", if on { "bar" } else { "icons" });
}

#[cfg(windows)]
pub fn set_bar_light(light: bool) {
    *lock(&BAR_LIGHT) = light;
    crate::ui::reg_set("bartheme", if light { "light" } else { "dark" });
}

#[cfg(windows)]
pub fn set_style(style: Style) {
    *lock(&STYLE) = style;
    crate::ui::reg_set("style", style.name());
}

#[cfg(windows)]
pub fn toggle_hidden(id: &str) {
    let text = {
        let mut h = lock(&HIDDEN);
        if let Some(i) = h.iter().position(|x| x == id) {
            h.remove(i);
        } else {
            h.push(id.to_string());
        }
        join_hidden(&h)
    };
    crate::ui::reg_set("hidden", &text);
}

#[cfg(windows)]
pub fn set_alerts(on: bool) {
    *lock(&ALERTS) = on;
    crate::ui::reg_set("alerts", if on { "1" } else { "0" });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_names_round_trip() {
        for s in [Style::Picture, Style::Number, Style::Flip] {
            assert_eq!(Style::parse(s.name()), s);
        }
        assert_eq!(Style::parse("gauge"), Style::Picture); // setting from v0.3.x
        assert_eq!(Style::parse("nonsense"), Style::Flip);
    }

    #[test]
    fn hidden_round_trip() {
        let v = vec!["a:1".to_string(), "bt:my mouse".to_string()];
        assert_eq!(parse_hidden(&join_hidden(&v)), v);
        assert!(parse_hidden("\n \n").is_empty());
    }
}
