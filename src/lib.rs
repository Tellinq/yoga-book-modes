use hinge::{HingeSensor};
use rotation::{Orientation, Tilt, AccelSensor};

/// Classify the device mode based on hinge degree and accel data (direct port of classify_mode).
pub fn classify_mode(hinge_deg: f64, top_orient: Orientation, top_tilt: Tilt, bot_orient: Orientation, bot_tilt: Tilt) -> String {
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
    if hinge_deg < 182.0 {
        if top_orient == Orientation::Normal && bot_orient == Orientation::Normal {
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

    let mut mode = classify_mode(degree, top_o, top_t, bot_o, bot_t);
    if unknown_sticky && mode == "Unknown" && !prev_mode.is_empty() {
        mode = prev_mode.to_string();
    }
    mode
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

        let mode = classify_mode(degree, top_o, top_t, bot_o, bot_t);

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