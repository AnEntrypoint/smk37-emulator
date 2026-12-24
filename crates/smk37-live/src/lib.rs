pub mod apart;
pub mod boot;
pub mod bridge;
pub mod builds;
pub mod cases;
pub mod chip;
pub mod compare;
pub mod crew;
pub mod delay;
pub mod examine;
pub mod faults;
pub mod flash;
pub mod glass;
pub mod hands;
pub mod flaws;
pub mod hear;
pub mod judge;
pub mod keyboard;
pub mod load;
pub mod meet;
pub mod midi;
pub mod midi_ports;
pub mod pace;
pub mod partner;
pub mod picture;
pub mod play;
pub mod prints;
pub mod random;
pub mod agreement;
pub mod real_partner;
pub mod right_of_way;
pub mod session;
pub mod shrink;
pub mod sound_card;
pub mod steps;
pub mod terminal;
pub mod tie;
pub mod time;
pub mod truths;
pub mod unpng;
pub mod update;
pub mod wav;
pub mod written;

pub fn reason(panic: Box<dyn std::any::Any + Send>) -> String {
    panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "without a reason".into())
}
