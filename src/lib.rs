pub mod conf;
pub mod dock;
pub mod inputs;
pub mod monitors;
pub mod tablet;

use iio_hinge_rs::{HingeSensor};
use iio_rotation_rs::{Orientation, Tilt, AccelSensor};
use std::time::{Duration, Instant};

/// Hinge angle (degrees) at or below which an open laptop is reported as `Laptop:ClosingLid`.
pub const CLOSING_LID_ANGLE: f64 = 75.0;
/// Once `Laptop:ClosingLid`, the lid has to open this many degrees past the closing angle to
/// count as open again, so the mode doesn't flicker around the threshold.
pub const CLOSING_LID_HYSTERESIS: f64 = 10.0;

/// Classify the device mode based on hinge degree and accel data (direct port of classify_mode).
pub fn classify_mode(hinge_deg: f64, top_orient: Orientation, top_tilt: Tilt, bot_orient: Orientation, bot_tilt: Tilt) -> String {
    classify_mode_with(hinge_deg, top_orient, top_tilt, bot_orient, bot_tilt, "", CLOSING_LID_ANGLE)
}

/// Like [`classify_mode`], with the previous mode (for hysteresis, `""` if none) and the angle
/// below which the lid counts as closing.
pub fn classify_mode_with(
    hinge_deg: f64,
    top_orient: Orientation,
    top_tilt: Tilt,
    bot_orient: Orientation,
    bot_tilt: Tilt,
    prev_mode: &str,
    closing_lid_angle: f64,
) -> String {
    let closing_lid_angle = if prev_mode == "Laptop:ClosingLid" {
        closing_lid_angle + CLOSING_LID_HYSTERESIS
    } else {
        closing_lid_angle
    };
    classify(hinge_deg, top_orient, top_tilt, bot_orient, bot_tilt, closing_lid_angle)
}

fn classify(hinge_deg: f64, top_orient: Orientation, top_tilt: Tilt, bot_orient: Orientation, bot_tilt: Tilt, closing_lid_angle: f64) -> String {
    if hinge_deg >= 340.0 {
        let top_orient_str = format!("{:?}", top_orient).to_lowercase();
        if hinge_deg >= 356.0 || hinge_deg <= 4.0 {
            return format!("Tablet:Flat:{}", top_orient_str);
        }
        if top_orient == Orientation::Normal {
            return "Tablet:Canvas".to_string();
        }
        return format!("Tablet:Flat:{}", top_orient_str);
    }

    if hinge_deg > 180.0 {
        if top_orient == Orientation::BottomUp && bot_orient == Orientation::Normal && top_tilt == Tilt::TiltedDown && bot_tilt == Tilt::TiltedDown {
            return "Tent".to_string();
        }
    }

    if hinge_deg <= 340.0 {
        if top_orient == bot_orient && (top_orient == Orientation::LeftUp || top_orient == Orientation::RightUp) {
            return if top_orient == Orientation::LeftUp { "Book:Left".to_string() } else { "Book:Right".to_string() };
        }
    }

    if hinge_deg > 270.0 {
        if top_orient == Orientation::Normal && (bot_tilt == Tilt::FaceUp || bot_tilt == Tilt::TiltedUp) && top_tilt != bot_tilt {
            return "Stand".to_string();
        }
    }

    if hinge_deg <= 0.0 {
        return "Laptop:Closed".to_string();
    }
    // Lying flat, a display's accelerometer can't tell its orientation either (gravity is
    // almost all on one axis), so the orientation carries over from before it was laid down
    // and may be stale, e.g. sideways from when the laptop was picked up. A flat base is taken
    // to be the right way round; otherwise a stale reading would keep it out of the laptop
    // postures for as long as it lies there.
    let base_upright = bot_orient == Orientation::Normal || matches!(bot_tilt, Tilt::FaceUp | Tilt::FaceDown);
    // Nearly shut, the lid's accelerometer can't tell orientation apart (gravity is almost all
    // on one axis), so only the base is checked.
    if hinge_deg <= closing_lid_angle && base_upright {
        return "Laptop:ClosingLid".to_string();
    }
    if hinge_deg < 182.0 {
        if top_orient == Orientation::Normal && base_upright {
            if bot_tilt == Tilt::FaceDown {
                return "Laptop:Clamshell".to_string();
            }
            if bot_tilt == Tilt::TiltedDown || bot_tilt == Tilt::Vertical {
                return "Laptop:Propped".to_string();
            }
            return "Laptop".to_string();
        }
    }

    "Unknown".to_string()
}

/// Get the current mode once, with optional unknown sticky behavior.
pub fn get_current_mode(top_index: usize, bottom_index: usize, unknown_sticky: bool, prev_mode: &str) -> String {
    let hinges = HingeSensor::detect();
    let accels = AccelSensor::detect();

    if hinges.is_empty() || accels.len() < bottom_index + 1 {
        return "Unknown".to_string();
    }

    let hinge = &hinges[0];
    let top_accel = &accels[top_index];
    let bot_accel = &accels[bottom_index];

    let degree = hinge.compute_degree().unwrap_or(0.0);
    let (top_o, top_t) = top_accel.compute(Orientation::Normal, Tilt::Undefined).unwrap_or((Orientation::Normal, Tilt::Undefined));
    let (bot_o, bot_t) = bot_accel.compute(Orientation::Normal, Tilt::Undefined).unwrap_or((Orientation::Normal, Tilt::Undefined));

    let mut mode = classify_mode_with(degree, top_o, top_t, bot_o, bot_t, prev_mode, CLOSING_LID_ANGLE);
    if unknown_sticky && mode == "Unknown" && !prev_mode.is_empty() {
        mode = prev_mode.to_string();
    }
    mode
}

/// Follows the posture over time: keeps the sensors open between readings and feeds each
/// reading's orientations and mode into the next, for hysteresis.
pub struct PostureTracker {
    hinge: Option<HingeSensor>,
    /// The top display's accelerometer, then the bottom display's.
    accels: Option<(AccelSensor, AccelSensor)>,
    top: (Orientation, Tilt),
    bottom: (Orientation, Tilt),
    mode: Option<String>,
    closing_lid_angle: f64,
    /// How long `Unknown` readings keep the previous mode; `None` to report them right away.
    keep_unknown: Option<Duration>,
    /// When the current run of `Unknown` readings started.
    unknown_since: Option<Instant>,
}

impl PostureTracker {
    /// Detects the sensors; `top_index` and `bottom_index` pick the displays' accelerometers.
    pub fn new(top_index: usize, bottom_index: usize) -> Self {
        let hinge = HingeSensor::detect().into_iter().next();
        let mut accels: Vec<Option<AccelSensor>> = AccelSensor::detect().into_iter().map(Some).collect();
        let mut take = |index: usize| accels.get_mut(index).and_then(Option::take);
        let (top, bottom) = (take(top_index), take(bottom_index));
        Self {
            hinge,
            accels: top.zip(bottom),
            top: (Orientation::Normal, Tilt::Undefined),
            bottom: (Orientation::Normal, Tilt::Undefined),
            mode: None,
            closing_lid_angle: CLOSING_LID_ANGLE,
            keep_unknown: None,
            unknown_since: None,
        }
    }

    /// Hinge angle at or below which the lid counts as closing (default [`CLOSING_LID_ANGLE`]).
    pub fn closing_lid_angle(mut self, angle: f64) -> Self {
        self.closing_lid_angle = angle;
        self
    }

    /// Keeps the previous mode when a reading is `Unknown`, which shows up briefly while moving
    /// between postures, for as long as the readings stay `Unknown`.
    ///
    /// Prefer [`keep_unknown_for`](Self::keep_unknown_for): a posture the sensors can't place
    /// then doesn't leave a stale mode behind indefinitely.
    pub fn keep_unknown(mut self, keep: bool) -> Self {
        self.keep_unknown = keep.then_some(Duration::MAX);
        self
    }

    /// Keeps the previous mode through `Unknown` readings for up to `duration`, long enough to
    /// ride out moving between postures; after that, the mode is `Unknown`.
    pub fn keep_unknown_for(mut self, duration: Duration) -> Self {
        self.keep_unknown = Some(duration);
        self
    }

    /// The mode from the last update, if any.
    pub fn mode(&self) -> Option<&str> {
        self.mode.as_deref()
    }

    /// Hinge angle in degrees: 0 closed, 180 flat, 360 folded back.
    pub fn hinge_angle(&self) -> Option<f64> {
        self.hinge.as_ref()?.compute_degree().ok()
    }

    /// Re-reads the sensors and returns the current mode, e.g. `Laptop:Clamshell` or `Tent`.
    /// `None` if the hinge sensor isn't available.
    pub fn update(&mut self) -> Option<&str> {
        let angle = self.hinge_angle()?;
        self.update_with_hinge(angle)
    }

    /// Like [`update`](Self::update), with the hinge angle given instead of read.
    ///
    /// Without accelerometers, the hinge alone still tells a closing or closed lid apart; any
    /// other posture gives `None`.
    pub fn update_with_hinge(&mut self, angle: f64) -> Option<&str> {
        let prev = self.mode.as_deref().unwrap_or("");
        let Some((top_sensor, bottom_sensor)) = &self.accels else {
            let mode = classify_mode_with(angle, Orientation::Normal, Tilt::Undefined, Orientation::Normal, Tilt::Undefined, prev, self.closing_lid_angle);
            self.mode = matches!(mode.as_str(), "Laptop:ClosingLid" | "Laptop:Closed").then_some(mode);
            return self.mode.as_deref();
        };
        let top = top_sensor.compute(self.top.0, self.top.1).ok()?;
        let bottom = bottom_sensor.compute(self.bottom.0, self.bottom.1).ok()?;
        self.top = top;
        self.bottom = bottom;
        let mode = classify_mode_with(angle, top.0, top.1, bottom.0, bottom.1, prev, self.closing_lid_angle);
        self.record(mode, Instant::now())
    }

    /// Takes a classified mode, holding on to the previous one through `Unknown` readings as
    /// configured.
    fn record(&mut self, mode: String, now: Instant) -> Option<&str> {
        if mode != "Unknown" {
            self.unknown_since = None;
            self.mode = Some(mode);
            return self.mode.as_deref();
        }
        let since = *self.unknown_since.get_or_insert(now);
        let keep = self.mode.is_some()
            && self.keep_unknown.is_some_and(|limit| now.duration_since(since) < limit);
        if !keep {
            self.mode = Some(mode);
        }
        self.mode.as_deref()
    }
}

/// Example run function for library usage: Polls sensors and classifies mode.
pub fn run(top_index: usize, bottom_index: usize, poll_ms: u64) {
    let hinges = HingeSensor::detect();
    let accels = AccelSensor::detect();

    if hinges.is_empty() || accels.len() < 2 {
        eprintln!("Sensors not detected");
        return;
    }

    let hinge = &hinges[0]; // Auto-detect first hinge
    let top_accel = &accels[top_index];
    let bot_accel = &accels[bottom_index];

    let mut prev_top_o = Orientation::Normal;
    let mut prev_top_t = Tilt::Undefined;
    let mut prev_bot_o = Orientation::Normal;
    let mut prev_bot_t = Tilt::Undefined;

    let mut prev_mode = String::new();

    loop {
        let degree = hinge.compute_degree().unwrap_or(0.0);
        let (top_o, top_t) = top_accel.compute(prev_top_o, prev_top_t).unwrap_or((Orientation::Undefined, Tilt::Undefined));
        let (bot_o, bot_t) = bot_accel.compute(prev_bot_o, prev_bot_t).unwrap_or((Orientation::Undefined, Tilt::Undefined));

        let mode = classify_mode_with(degree, top_o, top_t, bot_o, bot_t, &prev_mode, CLOSING_LID_ANGLE);

        // Example: Print on change (add formats/options as needed)
        if mode != prev_mode {
            println!("Mode: {}, {}, {:?}, {:?}, {:?}, {:?}", mode, degree, top_o, top_t, bot_o, bot_t);
            prev_mode = mode;
        }

        prev_top_o = top_o;
        prev_top_t = top_t;
        prev_bot_o = bot_o;
        prev_bot_t = bot_t;

        std::thread::sleep(std::time::Duration::from_millis(poll_ms));
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: (Orientation, Tilt, Orientation, Tilt) =
        (Orientation::Normal, Tilt::TiltedDown, Orientation::Normal, Tilt::FaceDown);

    fn mode(hinge: f64, prev: &str) -> String {
        let (top_o, top_t, bot_o, bot_t) = LAPTOP;
        classify_mode_with(hinge, top_o, top_t, bot_o, bot_t, prev, CLOSING_LID_ANGLE)
    }

    #[test]
    fn closing_lid() {
        assert_eq!(mode(120.0, ""), "Laptop:Clamshell");
        assert_eq!(mode(30.0, ""), "Laptop:ClosingLid");
        assert_eq!(mode(CLOSING_LID_ANGLE, ""), "Laptop:ClosingLid");
        assert_eq!(mode(0.0, ""), "Laptop:Closed");
    }

    #[test]
    fn closing_lid_hysteresis() {
        // Just above the threshold: still closing if it was, open otherwise.
        assert_eq!(mode(CLOSING_LID_ANGLE + 5.0, "Laptop:ClosingLid"), "Laptop:ClosingLid");
        assert_eq!(mode(CLOSING_LID_ANGLE + 5.0, "Laptop:Clamshell"), "Laptop:Clamshell");
        assert_eq!(mode(CLOSING_LID_ANGLE + CLOSING_LID_HYSTERESIS + 1.0, "Laptop:ClosingLid"), "Laptop:Clamshell");
    }

    #[test]
    fn flat_base_with_stale_orientation_is_still_a_laptop() {
        // The base lies flat (FaceDown), so its orientation is whatever it was before, here
        // sideways from being picked up.
        for stale in [Orientation::LeftUp, Orientation::RightUp, Orientation::BottomUp, Orientation::Undefined] {
            let clamshell = classify_mode(120.0, Orientation::Normal, Tilt::Vertical, stale, Tilt::FaceDown);
            assert_eq!(clamshell, "Laptop:Clamshell", "base {stale:?}");
            let closing = classify_mode(30.0, Orientation::Undefined, Tilt::FaceDown, stale, Tilt::FaceDown);
            assert_eq!(closing, "Laptop:ClosingLid", "base {stale:?}");
        }
    }

    #[test]
    fn upright_base_orientation_still_counts() {
        // Not flat: a sideways base is held sideways, not a laptop.
        let mode = classify_mode(120.0, Orientation::Normal, Tilt::Vertical, Orientation::LeftUp, Tilt::TiltedDown);
        assert_ne!(mode, "Laptop:Propped");
        assert!(!mode.starts_with("Laptop"));
    }

    #[test]
    fn tracker_without_accels_only_reports_closing() {
        let mut tracker = PostureTracker {
            hinge: None,
            accels: None,
            top: (Orientation::Normal, Tilt::Undefined),
            bottom: (Orientation::Normal, Tilt::Undefined),
            mode: None,
            closing_lid_angle: CLOSING_LID_ANGLE,
            keep_unknown: Some(Duration::MAX),
            unknown_since: None,
        };
        assert_eq!(tracker.update_with_hinge(120.0), None);
        assert_eq!(tracker.update_with_hinge(30.0), Some("Laptop:ClosingLid"));
        // Hysteresis carries over from the previous reading.
        assert_eq!(tracker.update_with_hinge(CLOSING_LID_ANGLE + 5.0), Some("Laptop:ClosingLid"));
        assert_eq!(tracker.update_with_hinge(0.0), Some("Laptop:Closed"));
        assert_eq!(tracker.update_with_hinge(120.0), None);
    }

    #[test]
    fn closing_lid_ignores_lid_orientation() {
        let (_, top_t, bot_o, bot_t) = LAPTOP;
        let mode = classify_mode(20.0, Orientation::Undefined, top_t, bot_o, bot_t);
        assert_eq!(mode, "Laptop:ClosingLid");
    }

    fn tracker(keep_unknown: Option<Duration>) -> PostureTracker {
        PostureTracker {
            hinge: None,
            accels: None,
            top: (Orientation::Normal, Tilt::Undefined),
            bottom: (Orientation::Normal, Tilt::Undefined),
            mode: None,
            closing_lid_angle: CLOSING_LID_ANGLE,
            keep_unknown,
            unknown_since: None,
        }
    }

    #[test]
    fn unknown_kept_for_a_limited_time() {
        let mut tracker = tracker(Some(Duration::from_secs(3)));
        let start = Instant::now();
        let unknown = || "Unknown".to_string();
        assert_eq!(tracker.record("Laptop:Clamshell".into(), start), Some("Laptop:Clamshell"));
        assert_eq!(tracker.record(unknown(), start), Some("Laptop:Clamshell"));
        assert_eq!(tracker.record(unknown(), start + Duration::from_secs(2)), Some("Laptop:Clamshell"));
        assert_eq!(tracker.record(unknown(), start + Duration::from_secs(3)), Some("Unknown"));
        // A placed reading resets the clock.
        assert_eq!(tracker.record("Tent".into(), start + Duration::from_secs(4)), Some("Tent"));
        assert_eq!(tracker.record(unknown(), start + Duration::from_secs(5)), Some("Tent"));
    }

    #[test]
    fn keep_unknown_flag_still_works() {
        let start = Instant::now();
        let mut forever = tracker(Some(Duration::MAX));
        forever.record("Laptop".into(), start);
        let later = start + Duration::from_secs(3600);
        assert_eq!(forever.record("Unknown".into(), later), Some("Laptop"));
        let mut never = tracker(None);
        never.record("Laptop".into(), start);
        assert_eq!(never.record("Unknown".into(), start), Some("Unknown"));
    }
}
