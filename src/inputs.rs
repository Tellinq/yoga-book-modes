//! Physical keyboards, which keep the device out of tablet mode.

use std::{fs, path::Path};

use evdev::KeyCode;

/// The Yoga's own keyboards (USB and the detachable Bluetooth one) are Lenovo's.
const LENOVO_VENDOR: u32 = 0x17ef;
const BUS_USB: u32 = 0x0003;
const BUS_BLUETOOTH: u32 = 0x0005;
/// Mice and media-key interfaces also report keys, but not letters.
const KEYBOARD_KEYS: [KeyCode; 5] = [KeyCode::KEY_Q, KeyCode::KEY_A, KeyCode::KEY_Z, KeyCode::KEY_ENTER, KeyCode::KEY_SPACE];

pub fn external_keyboard_connected(ignore: &[String]) -> bool {
    external_keyboard_in(Path::new("/sys/class/input"), ignore)
}

fn external_keyboard_in(class: &Path, ignore: &[String]) -> bool {
    let Ok(entries) = fs::read_dir(class) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if !entry.file_name().to_string_lossy().starts_with("input") {
            return false;
        }
        let read = |file: &str| fs::read_to_string(path.join(file)).unwrap_or_default().trim().to_string();
        let hex = |file: &str| u32::from_str_radix(&read(file), 16).unwrap_or(0);
        let virtual_device = fs::canonicalize(&path).is_ok_and(|real| real.to_string_lossy().contains("/devices/virtual/"));
        let name = read("name");
        let physical_bus = matches!(hex("id/bustype"), BUS_USB | BUS_BLUETOOTH);
        !virtual_device
            && physical_bus
            && hex("id/vendor") != LENOVO_VENDOR
            && !ignore.iter().any(|ignored| name.contains(ignored.as_str()))
            && has_keys(&read("capabilities/key"), &KEYBOARD_KEYS)
    })
}

/// `bitmap` is a sysfs key capability bitmap: hex words, most significant first.
fn has_keys(bitmap: &str, keys: &[KeyCode]) -> bool {
    let words: Vec<u64> = bitmap.split_whitespace().rev().map(|w| u64::from_str_radix(w, 16).unwrap_or(0)).collect();
    keys.iter().map(|key| usize::from(key.0)).all(|key| words.get(key / 64).is_some_and(|word| word >> (key % 64) & 1 == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_bitmap() {
        let all: u64 = KEYBOARD_KEYS.iter().map(|key| 1u64 << key.0).sum();
        let bitmap = format!("ffffffff ffffffff {all:x}");
        assert!(has_keys(&bitmap, &KEYBOARD_KEYS));
        assert!(!has_keys("0 0 1000", &KEYBOARD_KEYS));
        assert!(!has_keys("", &KEYBOARD_KEYS));
    }
}
