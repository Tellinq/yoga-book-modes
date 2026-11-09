//! ```text
//! yoga-book-modes                  print posture changes
//! yoga-book-modes tablet-switch [--config FILE] [--state FILE] [--dry-run]
//! yoga-book-modes status [--state FILE]
//! yoga-book-modes set KEY VALUE [--config FILE]
//! ```
//!
//! `tablet-switch` owns a virtual `SW_TABLET_MODE` switch, rereads its config when it changes and
//! writes its state for status displays.

use std::{
    env, fs, io,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use evdev::{
    AttributeSet, BusType, EventType, InputEvent, InputId, SwitchCode, uinput::VirtualDevice,
};
use yoga_book_modes::{
    PostureTracker, conf,
    dock::{DockPosition, DockSensor},
    inputs, monitors,
    tablet::{Config, Decision, Inputs, Policy},
};

const TOP_ACCEL: usize = 0;
const BOTTOM_ACCEL: usize = 1;
const UNKNOWN_GRACE: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(250);
const DEVICE_POLL: Duration = Duration::from_secs(2);
/// The IIO devices can come back under other numbers after a resume.
const REDETECT_AFTER_FAILURES: u32 = 10;

fn main() -> ExitCode {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let command = if args.is_empty() { None } else { Some(args.remove(0)) };
    match command.as_deref() {
        None => {
            yoga_book_modes::run(TOP_ACCEL, BOTTOM_ACCEL, 500);
            ExitCode::SUCCESS
        }
        Some("tablet-switch") => finish(tablet_switch(&args)),
        Some("status") => finish(status(&args)),
        Some("set") => finish(set(&args)),
        Some(other) => {
            eprintln!("unknown command {other}; try tablet-switch, status or set");
            ExitCode::from(2)
        }
    }
}

fn finish(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("yoga-book-modes: {err}");
            ExitCode::FAILURE
        }
    }
}

fn option(args: &[String], name: &str) -> Option<PathBuf> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn config_path(args: &[String]) -> PathBuf {
    option(args, "--config").unwrap_or_else(|| conf::config_path("yoga-book-modes.conf"))
}

fn state_path(args: &[String]) -> PathBuf {
    option(args, "--state").unwrap_or_else(|| conf::state_path("yoga-book-modes"))
}

fn status(args: &[String]) -> io::Result<()> {
    print!("{}", conf::status(&state_path(args)));
    Ok(())
}

fn without_options(args: &[String]) -> Vec<&String> {
    let mut positional = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg.starts_with("--") {
            rest.next();
        } else {
            positional.push(arg);
        }
    }
    positional
}

fn set(args: &[String]) -> io::Result<()> {
    let [key, value] = without_options(args)[..] else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: set KEY VALUE"));
    };
    let path = config_path(args);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let changed = Config::set(&text, key, value).map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    conf::write_atomic(&path, &changed)
}

type Posture = Arc<Mutex<(Option<String>, Option<f64>)>>;

/// Sensor reads can block for seconds after a resume, so they stay off the main loop.
fn spawn_posture(posture: Posture) -> io::Result<()> {
    thread::Builder::new().name("posture".into()).spawn(move || {
        let mut tracker = PostureTracker::new(TOP_ACCEL, BOTTOM_ACCEL).keep_unknown_for(UNKNOWN_GRACE);
        let mut failures = 0;
        loop {
            let started = Instant::now();
            let angle = tracker.hinge_angle();
            let mode = angle.and_then(|angle| tracker.update_with_hinge(angle)).map(str::to_string);
            *posture.lock().unwrap() = (mode.clone(), angle);
            failures = if mode.is_some() { 0 } else { failures + 1 };
            if failures >= REDETECT_AFTER_FAILURES {
                failures = 0;
                tracker = PostureTracker::new(TOP_ACCEL, BOTTOM_ACCEL).keep_unknown_for(UNKNOWN_GRACE);
            }
            thread::sleep(POLL.saturating_sub(started.elapsed()));
        }
    })?;
    Ok(())
}

fn create_switch() -> io::Result<VirtualDevice> {
    let mut switches = AttributeSet::<SwitchCode>::new();
    switches.insert(SwitchCode::SW_TABLET_MODE);
    VirtualDevice::builder()?
        .name("Yoga Book 9 tablet mode switch")
        .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x17ef, 0x0002, 1))
        .with_switches(&switches)?
        .build()
}

fn tablet_switch(args: &[String]) -> io::Result<()> {
    let config_path = config_path(args);
    let state_path = state_path(args);
    let dry_run = args.iter().any(|a| a == "--dry-run");

    let mut device = if dry_run { None } else { Some(create_switch()?) };
    let posture = Posture::default();
    spawn_posture(posture.clone())?;

    let (mut config, warnings) = Config::load(&config_path);
    warnings.iter().for_each(|w| eprintln!("{}: {w}", config_path.display()));
    let mut config_mtime = conf::mtime(&config_path);
    let mut dock = DockSensor::new(None);
    let mut policy = Policy::default();
    let (mut connected, mut keyboard) = (monitors::MonitorSet::default(), false);
    let mut last_scan: Option<Instant> = None;
    let mut last_tablet = None;
    let mut last_state = String::new();

    loop {
        if conf::mtime(&config_path) != config_mtime {
            config_mtime = conf::mtime(&config_path);
            let (new, warnings) = Config::load(&config_path);
            warnings.iter().for_each(|w| eprintln!("{}: {w}", config_path.display()));
            config = new;
        }
        if last_scan.is_none_or(|at| at.elapsed() >= DEVICE_POLL) {
            last_scan = Some(Instant::now());
            connected = monitors::connected_external();
            keyboard = inputs::external_keyboard_connected(&config.ignore_keyboards);
        }
        let (mode, hinge) = posture.lock().unwrap().clone();
        let dock_position = dock.read().unwrap_or(DockPosition::Detached);
        let snapshot = Inputs { mode, hinge, dock: dock_position, monitors: connected.clone(), external_keyboard: keyboard };
        let Decision { tablet, reason } = policy.decide(&config, &snapshot);

        if last_tablet != Some(tablet) {
            eprintln!("tablet mode {} ({reason})", if tablet { "on" } else { "off" });
            if let Some(device) = &mut device {
                device.emit(&[InputEvent::new(EventType::SWITCH.0, SwitchCode::SW_TABLET_MODE.0, tablet as i32)])?;
            }
            last_tablet = Some(tablet);
        }
        let state = render_state(&config, &snapshot, tablet, reason);
        if state != last_state {
            if let Err(err) = conf::write_atomic(&state_path, &state) {
                eprintln!("{}: {err}", state_path.display());
            }
            if dry_run {
                println!("{state}---");
            }
            last_state = state;
        }
        thread::sleep(POLL);
    }
}

fn render_state(config: &Config, inputs: &Inputs, tablet: bool, reason: &str) -> String {
    let angle = inputs.hinge.map_or("unknown".to_string(), |a| format!("{a:.0}"));
    format!(
        "pid={}\ntablet_mode={}\nreason={reason}\nmode={}\nhinge={angle}\ndock={}\nmonitors={}\nexternal_keyboard={}\n{}",
        std::process::id(),
        tablet as u8,
        inputs.mode.as_deref().unwrap_or("unknown"),
        inputs.dock.as_str(),
        inputs.monitors,
        inputs.external_keyboard as u8,
        config.describe(),
    )
}
