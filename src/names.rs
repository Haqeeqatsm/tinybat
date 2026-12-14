//! Optional device renaming. Put a file called `tinybat.ini` next to `tinybat.exe`:
//!
//!   # lines starting with # are ignored
//!   Pulsar 8K Dongle = Pulsar X2 CrazyLight
//!   pulsar:3710:abcd = Pulsar X2 CrazyLight
//!
//! The left side is either the name tinybat shows now, or the device id that
//! `tinybat --once` prints in square brackets. Case does not matter.

use crate::battery::Device;

/// (lowercased key, new name) for every valid `key = name` line.
pub fn parse(text: &str) -> Vec<(String, String)> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            let (key, value) = (key.trim(), value.trim());
            (!key.is_empty() && !value.is_empty()).then(|| (key.to_lowercase(), value.to_string()))
        })
        .collect()
}

pub fn rename(devs: &mut [Device], rules: &[(String, String)]) {
    for d in devs {
        let id = d.id.to_lowercase();
        let name = d.name.to_lowercase();
        if let Some((_, new)) = rules.iter().find(|(k, _)| *k == id || *k == name) {
            d.name = new.clone();
        }
    }
}

/// Reads `tinybat.ini` next to the exe, if there is one, and renames matching devices.
pub fn apply(devs: &mut [Device]) {
    let Some(path) = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("tinybat.ini"))
    else {
        return;
    };
    if let Ok(text) = std::fs::read_to_string(path) {
        rename(devs, &parse(&text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::Kind;

    fn dev(id: &str, name: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            kind: Kind::Mouse,
            reading: None,
            stale: false,
        }
    }

    #[test]
    fn parses_lines_and_skips_comments_blanks_and_junk() {
        let text = "\u{feff}# my devices\n\n  Pulsar 8K Dongle = Pulsar X2  \n; also a comment\nno equals here\n= no key\nkey =\nA:B = C = D\n";
        assert_eq!(
            parse(text),
            vec![
                ("pulsar 8k dongle".to_string(), "Pulsar X2".to_string()),
                ("a:b".to_string(), "C = D".to_string()),
            ]
        );
        assert!(parse("").is_empty());
    }

    #[test]
    fn renames_by_name_or_by_id_ignoring_case() {
        let rules =
            parse("pulsar 8k dongle = Pulsar X2 CrazyLight\nLogitech:046D:0B18 = Headset\n");
        let mut devs = vec![
            dev("pulsar:3710:0001", "Pulsar 8K Dongle"),
            dev("logitech:046d:0b18", "G522 LIGHTSPEED"),
            dev("other:1:2", "Something else"),
        ];
        rename(&mut devs, &rules);
        assert_eq!(devs[0].name, "Pulsar X2 CrazyLight");
        assert_eq!(devs[1].name, "Headset");
        assert_eq!(devs[2].name, "Something else");
        // ids never change, so the last-known reading still follows the device
        assert_eq!(devs[0].id, "pulsar:3710:0001");
    }

    #[test]
    fn no_rules_changes_nothing() {
        let mut devs = vec![dev("a", "A")];
        rename(&mut devs, &[]);
        assert_eq!(devs[0].name, "A");
    }
}
