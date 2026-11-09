//! Reads the keyboard dock position exposed by the `lenovo-yb9-kbdock` driver.
//!
//! The driver publishes `keyboard_position` in sysfs: `0` = detached, `1` = docked on the
//! top half of the lower display, `2` = docked on the bottom half.

use std::{
    fs::{self, File},
    io::{Read, Seek},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    time::Duration,
};

const DRIVER_DIR: &str = "/sys/bus/wmi/drivers/lenovo-yb9-kbdock";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockPosition {
    Detached,
    Top,
    Bottom,
}

impl DockPosition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Detached => "detached",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "0" => Some(Self::Detached),
            "1" => Some(Self::Top),
            "2" => Some(Self::Bottom),
            _ => None,
        }
    }
}

pub struct DockSensor {
    /// Fixed path given on the command line (useful for testing without the hardware).
    fixed: Option<PathBuf>,
    /// Cached path to the driver's attribute; re-discovered if the module is reloaded.
    found: Option<PathBuf>,
    open: Option<File>,
}

impl DockSensor {
    pub fn new(fixed: Option<PathBuf>) -> Self {
        Self { fixed, found: None, open: None }
    }

    /// Returns when the driver signals a change (`sysfs_notify`) or after `interval`, whichever
    /// comes first; older drivers and plain test files never signal.
    pub fn wait(&mut self, interval: Duration) -> Option<DockPosition> {
        if self.open.is_none() {
            let path = self.fixed.clone().or_else(|| {
                self.found = self.found.take().or_else(find_attr);
                self.found.clone()
            });
            self.open = path.and_then(|path| File::open(path).ok());
            if self.open.is_some() {
                // sysfs only signals changes after a first read.
                return self.read_open();
            }
        }
        let Some(file) = &self.open else {
            std::thread::sleep(interval);
            return None;
        };
        let mut pollfd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLPRI | libc::POLLERR, revents: 0 };
        let timeout = interval.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: one valid pollfd, which outlives the call.
        unsafe { libc::poll(&mut pollfd, 1, timeout) };
        self.read_open()
    }

    fn read_open(&mut self) -> Option<DockPosition> {
        let mut text = String::new();
        let file = self.open.as_mut()?;
        let read = file.rewind().and_then(|()| file.read_to_string(&mut text));
        let position = read.ok().and_then(|_| DockPosition::parse(&text));
        if position.is_none() {
            self.open = None;
            self.found = None;
        }
        position
    }

    /// Returns `None` if the attribute is missing, unreadable or holds an unknown value.
    pub fn read(&mut self) -> Option<DockPosition> {
        if let Some(path) = &self.fixed {
            return read_attr(path);
        }
        if self.found.is_none() {
            self.found = find_attr();
        }
        let position = read_attr(self.found.as_ref()?);
        if position.is_none() {
            self.found = None;
        }
        position
    }
}

fn read_attr(path: &Path) -> Option<DockPosition> {
    DockPosition::parse(&fs::read_to_string(path).ok()?)
}

fn find_attr() -> Option<PathBuf> {
    fs::read_dir(DRIVER_DIR)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join("keyboard_position"))
        .find(|path| path.is_file())
}
