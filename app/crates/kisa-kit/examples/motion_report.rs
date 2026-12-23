//! Measures the motion helpers frame by frame in a headless runtime and sets
//! them against the exact curves:
//!
//!   cargo run -p kisa-kit --example motion_report
//!
//! The numbers in README.md come from here. Run it again after moving Rune to
//! another revision or touching a helper.

#[path = "motion_report/cases.rs"]
mod cases;
#[path = "motion_report/stage.rs"]
mod stage;

fn main() {
    let failed = cases::run();
    if failed > 0 {
        eprintln!("{failed} measurements are off");
        std::process::exit(1);
    }
}
