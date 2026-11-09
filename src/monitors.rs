//! External monitors, named by manufacturer and model from their EDID (`CRM 45WQHD240`) so a
//! monitor keeps its name on any port or dock. Sets of them are written `A + B`.

use std::{fmt, fs, path::Path};

const BUILT_IN_CONNECTORS: [&str; 3] = ["eDP", "LVDS", "DSI"];
const EDID_HEADER: [u8; 8] = [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0];
const EDID_MODEL_NAME: u8 = 0xfc;

pub fn connected_external() -> MonitorSet {
    connected_in(Path::new("/sys/class/drm"))
}

fn connected_in(drm: &Path) -> MonitorSet {
    let Ok(entries) = fs::read_dir(drm) else { return MonitorSet::default() };
    let names = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let (_card, connector) = name.split_once('-')?;
        if BUILT_IN_CONNECTORS.iter().any(|prefix| connector.starts_with(prefix)) {
            return None;
        }
        let status = fs::read_to_string(entry.path().join("status")).ok()?;
        if status.trim() != "connected" {
            return None;
        }
        let edid = fs::read(entry.path().join("edid")).unwrap_or_default();
        Some(edid_name(&edid).unwrap_or_else(|| format!("Unknown ({connector})")))
    });
    MonitorSet::new(names)
}

/// Falls back to the product code for monitors without a model name.
pub fn edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 || edid[..8] != EDID_HEADER {
        return None;
    }
    let id = u16::from_be_bytes([edid[8], edid[9]]);
    let manufacturer: String = [10, 5, 0].iter().map(|shift| char::from(b'@' + ((id >> shift) & 0x1f) as u8)).collect();
    let model = edid[54..126].chunks(18).find_map(|descriptor| {
        (descriptor[..3] == [0, 0, 0] && descriptor[3] == EDID_MODEL_NAME).then(|| {
            String::from_utf8_lossy(&descriptor[5..18]).split('\n').next().unwrap_or("").trim().to_string()
        })
    });
    let model = model
        .filter(|model| !model.is_empty())
        .unwrap_or_else(|| format!("{:04x}", u16::from_le_bytes([edid[10], edid[11]])));
    Some(format!("{manufacturer} {model}"))
}

/// Sorted, so the same monitors compare equal in any order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonitorSet(Vec<String>);

impl MonitorSet {
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        let mut names: Vec<String> = names.into_iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
        names.sort();
        Self(names)
    }

    pub fn parse(text: &str) -> Self {
        Self::new(text.split('+').map(String::from))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for MonitorSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(" + "))
    }
}

/// A set matches only exactly those monitors; blocked sets win over allowed ones.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorRule {
    pub allow_by_default: bool,
    pub allowed: Vec<MonitorSet>,
    pub blocked: Vec<MonitorSet>,
}

impl MonitorRule {
    pub fn check(&self, connected: &MonitorSet) -> (bool, &'static str) {
        if connected.is_empty() {
            (true, "no external monitors")
        } else if self.blocked.contains(connected) {
            (false, "these monitors are blocked")
        } else if self.allowed.contains(connected) {
            (true, "these monitors are allowed")
        } else if self.allow_by_default {
            (true, "external monitor connected")
        } else {
            (false, "external monitor connected")
        }
    }

    pub fn parse_sets(list: &[String]) -> Vec<MonitorSet> {
        list.iter().map(|set| MonitorSet::parse(set)).filter(|set| !set.is_empty()).collect()
    }

    pub fn join_sets(sets: &[MonitorSet]) -> String {
        sets.iter().map(MonitorSet::to_string).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edid(manufacturer: &[u8; 3], model: &[u8]) -> Vec<u8> {
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        let id = manufacturer.iter().fold(0u16, |id, c| (id << 5) | u16::from(c - b'@'));
        edid[8..10].copy_from_slice(&id.to_be_bytes());
        edid[10..12].copy_from_slice(&0x1b1fu16.to_le_bytes());
        edid[54..59].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
        let mut name = [b' '; 13];
        name[..model.len()].copy_from_slice(model);
        if model.len() < 13 {
            name[model.len()] = b'\n';
        }
        edid[59..72].copy_from_slice(&name);
        edid
    }

    #[test]
    fn names_from_edid() {
        assert_eq!(edid_name(&edid(b"CRM", b"45WQHD240")).as_deref(), Some("CRM 45WQHD240"));
        assert_eq!(edid_name(&edid(b"DEL", b"")).as_deref(), Some("DEL 1b1f"));
        assert_eq!(edid_name(&[0; 64]), None);
    }

    #[test]
    fn sets_compare_in_any_order() {
        assert_eq!(MonitorSet::parse("B + A"), MonitorSet::parse(" A+B "));
        assert_eq!(MonitorSet::parse("B + A").to_string(), "A + B");
        assert_ne!(MonitorSet::parse("A"), MonitorSet::parse("A + B"));
    }

    #[test]
    fn rules() {
        let rule = MonitorRule {
            allow_by_default: false,
            allowed: MonitorRule::parse_sets(&["Portable".into(), "Desk + Side".into()]),
            blocked: MonitorRule::parse_sets(&["Portable".into()]),
        };
        assert!(rule.check(&MonitorSet::default()).0);
        assert!(rule.check(&MonitorSet::parse("Side + Desk")).0);
        // Only that pair; one of them alone falls back to the default.
        assert!(!rule.check(&MonitorSet::parse("Desk")).0);
        // Blocked wins.
        assert!(!rule.check(&MonitorSet::parse("Portable")).0);
        assert_eq!(MonitorRule::join_sets(&rule.allowed), "Portable, Desk + Side");
    }
}
