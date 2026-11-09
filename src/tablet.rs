//! Whether the device counts as being in tablet mode, from its posture and what's attached.

use std::{fs, path::Path};

use crate::{
    conf,
    dock::DockPosition,
    monitors::{MonitorRule, MonitorSet},
};

/// Postures turn `Tablet` at 340°; leaving only below this keeps the switch from flickering.
pub const DEFAULT_EXIT_ANGLE: f64 = 330.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Force {
    Auto,
    On,
    Off,
}

impl Force {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub force: Force,
    /// `Tablet` also matches the postures under it, such as `Tablet:Flat:normal`.
    pub tablet_modes: Vec<String>,
    pub exit_angle: f64,
    pub dock_forces_laptop: bool,
    pub monitors: MonitorRule,
    pub external_keyboard_forces_laptop: bool,
    pub ignore_keyboards: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            force: Force::Auto,
            tablet_modes: vec!["Tablet".into()],
            exit_angle: DEFAULT_EXIT_ANGLE,
            dock_forces_laptop: true,
            monitors: MonitorRule { allow_by_default: false, allowed: Vec::new(), blocked: Vec::new() },
            external_keyboard_forces_laptop: true,
            ignore_keyboards: vec!["Steam Controller".into()],
        }
    }
}

impl Config {
    /// Unknown keys and unparsable values are skipped and reported as warnings.
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut config = Self::default();
        let (entries, mut warnings) = conf::entries(text);
        for entry in entries {
            let result = match entry.key {
                "force" => match entry.value {
                    "auto" => Ok(Force::Auto),
                    "on" => Ok(Force::On),
                    "off" => Ok(Force::Off),
                    _ => Err(entry.warning("auto, on or off")),
                }
                .map(|force| config.force = force),
                "tablet_modes" => {
                    config.tablet_modes = entry.list();
                    Ok(())
                }
                "ignore_keyboards" => {
                    config.ignore_keyboards = entry.list();
                    Ok(())
                }
                "exit_angle" => entry.number().map(|angle| config.exit_angle = angle),
                "dock_forces_laptop" => entry.flag().map(|on| config.dock_forces_laptop = on),
                "external_monitor_forces_laptop" => entry.flag().map(|on| config.monitors.allow_by_default = !on),
                "allowed_monitor_sets" => {
                    config.monitors.allowed = MonitorRule::parse_sets(&entry.list());
                    Ok(())
                }
                "blocked_monitor_sets" => {
                    config.monitors.blocked = MonitorRule::parse_sets(&entry.list());
                    Ok(())
                }
                "external_keyboard_forces_laptop" => entry.flag().map(|on| config.external_keyboard_forces_laptop = on),
                _ => Err(entry.unknown()),
            };
            warnings.extend(result.err());
        }
        (config, warnings)
    }

    pub fn load(path: &Path) -> (Self, Vec<String>) {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(_) => (Self::default(), Vec::new()),
        }
    }

    pub fn set(text: &str, key: &str, value: &str) -> Result<String, String> {
        if let Some(warning) = Self::parse(&format!("{key} = {value}")).1.into_iter().next() {
            return Err(warning.trim_start_matches("line 1: ").to_string());
        }
        Ok(conf::set(text, key, value))
    }

    pub fn describe(&self) -> String {
        format!(
            "force={}\ntablet_modes={}\nexit_angle={}\ndock_forces_laptop={}\nexternal_monitor_forces_laptop={}\nallowed_monitor_sets={}\nblocked_monitor_sets={}\nexternal_keyboard_forces_laptop={}\n",
            self.force.as_str(),
            self.tablet_modes.join(","),
            self.exit_angle,
            self.dock_forces_laptop as u8,
            !self.monitors.allow_by_default as u8,
            MonitorRule::join_sets(&self.monitors.allowed),
            MonitorRule::join_sets(&self.monitors.blocked),
            self.external_keyboard_forces_laptop as u8,
        )
    }

    fn counts_as_tablet(&self, mode: &str) -> bool {
        self.tablet_modes.iter().any(|pattern| {
            mode == pattern || mode.strip_prefix(pattern.as_str()).is_some_and(|rest| rest.starts_with(':'))
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inputs {
    pub mode: Option<String>,
    pub hinge: Option<f64>,
    pub dock: DockPosition,
    pub monitors: MonitorSet,
    pub external_keyboard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub tablet: bool,
    pub reason: &'static str,
}

#[derive(Debug, Default)]
pub struct Policy {
    tablet: bool,
    entered_as: String,
}

impl Policy {
    pub fn decide(&mut self, config: &Config, inputs: &Inputs) -> Decision {
        let laptop = |reason| Decision { tablet: false, reason };
        match config.force {
            Force::Auto => {}
            Force::On => {
                // Back in auto, the posture decides again instead of the hysteresis holding this.
                self.tablet = false;
                return Decision { tablet: true, reason: "forced on" };
            }
            Force::Off => {
                self.tablet = false;
                return laptop("forced off");
            }
        }
        let blocked = if config.dock_forces_laptop && inputs.dock != DockPosition::Detached {
            Some("keyboard docked")
        } else if let (false, why) = config.monitors.check(&inputs.monitors) {
            Some(why)
        } else if config.external_keyboard_forces_laptop && inputs.external_keyboard {
            Some("external keyboard connected")
        } else {
            None
        };
        if let Some(reason) = blocked {
            self.tablet = false;
            return laptop(reason);
        }

        let mode = inputs.mode.as_deref().filter(|mode| *mode != "Unknown");
        if let Some(mode) = mode.filter(|mode| config.counts_as_tablet(mode)) {
            if !self.tablet {
                self.entered_as = mode.to_string();
            }
            self.tablet = true;
            return Decision { tablet: true, reason: "tablet posture" };
        }
        if self.tablet {
            if mode.is_none() {
                return Decision { tablet: true, reason: "holding: posture unknown" };
            }
            let near_tablet_angle = self.entered_as.starts_with("Tablet")
                && inputs.hinge.is_some_and(|angle| angle >= config.exit_angle);
            if near_tablet_angle {
                return Decision { tablet: true, reason: "holding: near tablet angle" };
            }
        }
        self.tablet = false;
        laptop("not a tablet posture")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(mode: Option<&str>, hinge: f64) -> Inputs {
        Inputs {
            mode: mode.map(String::from),
            hinge: Some(hinge),
            dock: DockPosition::Detached,
            monitors: MonitorSet::default(),
            external_keyboard: false,
        }
    }

    #[test]
    fn detached_keyboard_alone_is_not_tablet_mode() {
        let mut policy = Policy::default();
        let decision = policy.decide(&Config::default(), &inputs(Some("Laptop:Clamshell"), 152.0));
        assert!(!decision.tablet);
    }

    #[test]
    fn tablet_postures_count_with_hysteresis() {
        let (config, mut policy) = (Config::default(), Policy::default());
        assert!(policy.decide(&config, &inputs(Some("Tablet:Flat:normal"), 345.0)).tablet);
        // Opened a little: still a tablet above the exit angle, not below it.
        assert!(policy.decide(&config, &inputs(Some("Book:Left"), 335.0)).tablet);
        assert!(!policy.decide(&config, &inputs(Some("Book:Left"), 325.0)).tablet);
        // And it doesn't come back until the posture does.
        assert!(!policy.decide(&config, &inputs(Some("Book:Left"), 335.0)).tablet);
    }

    #[test]
    fn unplaceable_posture_holds_the_state() {
        let (config, mut policy) = (Config::default(), Policy::default());
        assert!(policy.decide(&config, &inputs(Some("Tablet:Canvas"), 350.0)).tablet);
        assert!(policy.decide(&config, &inputs(None, 350.0)).tablet);
        assert!(policy.decide(&config, &inputs(Some("Unknown"), 300.0)).tablet);
        let mut laptop = Policy::default();
        assert!(!laptop.decide(&config, &inputs(None, 100.0)).tablet);
    }

    #[test]
    fn docking_and_external_devices_force_laptop() {
        let config = Config::default();
        for tweak in [
            |i: &mut Inputs| i.dock = DockPosition::Top,
            |i: &mut Inputs| i.monitors = MonitorSet::parse("Desk"),
            |i: &mut Inputs| i.external_keyboard = true,
        ] {
            let mut policy = Policy::default();
            assert!(policy.decide(&config, &inputs(Some("Tablet:Canvas"), 350.0)).tablet);
            let mut blocked = inputs(Some("Tablet:Canvas"), 350.0);
            tweak(&mut blocked);
            assert!(!policy.decide(&config, &blocked).tablet);
        }
    }

    #[test]
    fn config_selects_modes_and_blockers() {
        let (config, warnings) = Config::parse(
            "tablet_modes = Tablet, Book:Left # comment\nexternal_monitor_forces_laptop = no\nbogus = 1\n",
        );
        assert_eq!(warnings.len(), 1);
        let mut policy = Policy::default();
        let mut book = inputs(Some("Book:Left"), 200.0);
        book.monitors = MonitorSet::parse("Desk");
        assert!(policy.decide(&config, &book).tablet);
        assert!(!policy.decide(&config, &inputs(Some("Book:Right"), 200.0)).tablet);
        assert!(!config.counts_as_tablet("Tabletop"));
    }

    #[test]
    fn monitor_sets_override_the_default() {
        let (config, warnings) = Config::parse(
            "allowed_monitor_sets = Portable, Desk + Side\nblocked_monitor_sets = Desk + Side\n",
        );
        assert!(warnings.is_empty());
        let tablet = |monitors: &str| {
            let mut inputs = inputs(Some("Tablet:Canvas"), 350.0);
            inputs.monitors = MonitorSet::parse(monitors);
            Policy::default().decide(&config, &inputs).tablet
        };
        assert!(tablet(""));
        assert!(tablet("Portable"));
        assert!(!tablet("Side"));
        // In both lists: blocked wins.
        assert!(!tablet("Side + Desk"));
        assert!(config.describe().contains("allowed_monitor_sets=Portable, Desk + Side\n"));
    }

    #[test]
    fn force_overrides_everything() {
        let (on, _) = Config::parse("force = on\n");
        let mut policy = Policy::default();
        let mut docked = inputs(Some("Laptop"), 100.0);
        docked.dock = DockPosition::Bottom;
        assert_eq!(policy.decide(&on, &docked), Decision { tablet: true, reason: "forced on" });
        let (off, _) = Config::parse("force = off\n");
        assert!(!policy.decide(&off, &inputs(Some("Tablet:Canvas"), 350.0)).tablet);
        // Back to auto: forced-on doesn't linger through the hysteresis.
        assert!(!policy.decide(&Config::default(), &inputs(Some("Book:Left"), 335.0)).tablet);
    }

    #[test]
    fn set_checks_the_value() {
        let text = "exit_angle = 330\n";
        assert_eq!(Config::parse(&Config::set(text, "force", "on").unwrap()).0.force, Force::On);
        assert!(Config::set(text, "force", "maybe").is_err());
        assert!(Config::set(text, "exit_angle", "steep").is_err());
        assert!(Config::set(text, "bogus", "1").is_err());
        // The widget saves an empty list when every posture is unchecked.
        let none = Config::set(text, "tablet_modes", "").unwrap();
        assert!(Config::parse(&none).0.tablet_modes.is_empty());
    }
}
