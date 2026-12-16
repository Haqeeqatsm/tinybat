//! Things the user can switch: which devices are hidden from the tray icon and the
//! alerts, and whether low-battery alerts are on. The pure parts are tested everywhere;
//! the registry is only touched on Windows.

use std::sync::Mutex;

static HIDDEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static ALERTS: Mutex<bool> = Mutex::new(true);
static NUMBER: Mutex<bool> = Mutex::new(false);
static BAR: Mutex<bool> = Mutex::new(true);
static BAR_LIGHT: Mutex<bool> = Mutex::new(false);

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

/// true = the wide bar next to the tray; false = one small tray icon per device.
pub fn bar_mode() -> bool {
    *lock(&BAR)
}

/// true = light bar (dark text with a white outline); false = dark bar.
pub fn bar_light() -> bool {
    *lock(&BAR_LIGHT)
}

/// true = show the percentage as digits on the icon instead of the picture gauge.
pub fn number_style() -> bool {
    *lock(&NUMBER)
}

#[cfg(windows)]
pub fn load() {
    *lock(&HIDDEN) = crate::ui::reg_get("hidden").map(|s| parse_hidden(&s)).unwrap_or_default();
    *lock(&ALERTS) = crate::ui::reg_get("alerts").map(|s| s != "0").unwrap_or(true);
    *lock(&NUMBER) = crate::ui::reg_get("style").is_some_and(|s| s == "number");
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
pub fn set_number_style(on: bool) {
    *lock(&NUMBER) = on;
    crate::ui::reg_set("style", if on { "number" } else { "gauge" });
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
    fn hidden_round_trip() {
        let v = vec!["a:1".to_string(), "bt:my mouse".to_string()];
        assert_eq!(parse_hidden(&join_hidden(&v)), v);
        assert!(parse_hidden("\n \n").is_empty());
    }
}
