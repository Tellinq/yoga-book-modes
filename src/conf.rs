//! Config and state files shared by the Yoga Book daemons. Config files hold `key = value` lines
//! with `#` comments and comma-separated lists; state files hold `key=value` lines, including the
//! `pid` of the daemon writing them.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    pub line: usize,
    pub key: &'a str,
    pub value: &'a str,
}

pub fn entries(text: &str) -> (Vec<Entry<'_>>, Vec<String>) {
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = line.split('#').next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        match code.split_once('=') {
            Some((key, value)) => entries.push(Entry { line: index + 1, key: key.trim(), value: value.trim() }),
            None => warnings.push(format!("line {}: expected key = value", index + 1)),
        }
    }
    (entries, warnings)
}

impl Entry<'_> {
    pub fn warning(&self, expected: &str) -> String {
        format!("line {}: {}: expected {expected}", self.line, self.key)
    }

    pub fn flag(&self) -> Result<bool, String> {
        match self.value {
            "true" | "yes" | "on" | "1" => Ok(true),
            "false" | "no" | "off" | "0" => Ok(false),
            _ => Err(self.warning("true or false")),
        }
    }

    pub fn list(&self) -> Vec<String> {
        self.value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
    }

    pub fn number<T: std::str::FromStr>(&self) -> Result<T, String> {
        self.value.parse().map_err(|_| self.warning("a number"))
    }

    pub fn unknown(&self) -> String {
        format!("line {}: unknown key {}", self.line, self.key)
    }
}

/// Replaces the line setting `key`, keeping the rest of the file, or appends one.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let setting = format!("{key} = {value}");
    let mut found = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| {
            let code = line.split('#').next().unwrap_or("");
            let matches = code.split_once('=').is_some_and(|(k, _)| k.trim() == key);
            if matches && !found {
                found = true;
                setting.clone()
            } else {
                line.to_string()
            }
        })
        .collect();
    if !found {
        lines.push(setting);
    }
    lines.join("\n") + "\n"
}

pub fn config_path(name: &str) -> PathBuf {
    let dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .unwrap_or_else(|| ".".into());
    dir.join(name)
}

pub fn state_path(dir: &str) -> PathBuf {
    let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(env::temp_dir);
    runtime.join(dir).join("state")
}

pub fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
}

/// The state file, prefixed with whether its daemon is still alive: one that died leaves its
/// last state behind.
pub fn status(path: &Path) -> String {
    let state = fs::read_to_string(path).unwrap_or_default();
    let running = state
        .lines()
        .find_map(|line| line.strip_prefix("pid="))
        .is_some_and(|pid| Path::new("/proc").join(pid.trim()).join("exe").exists());
    format!("running={}\n{state}", running as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_replaces_or_appends_and_keeps_comments() {
        let text = "# modes\nmodes = a # inline\nangle = 330\n";
        assert_eq!(set(text, "modes", "a, b"), "# modes\nmodes = a, b\nangle = 330\n");
        assert_eq!(set(text, "force", "on"), "# modes\nmodes = a # inline\nangle = 330\nforce = on\n");
        assert_eq!(set("", "force", "off"), "force = off\n");
        // A commented-out setting stays a comment.
        assert_eq!(set("# force = on\n", "force", "off"), "# force = on\nforce = off\n");
    }

    #[test]
    fn entries_and_values() {
        let (entries, warnings) = entries("a = 1\n\n# c\nbad\nb = x, y,\nc = maybe\n");
        assert_eq!(warnings, ["line 4: expected key = value"]);
        assert_eq!(entries[0].number::<u32>(), Ok(1));
        assert_eq!(entries[1].list(), ["x", "y"]);
        assert_eq!(entries[2].flag(), Err("line 6: c: expected true or false".to_string()));
    }
}
