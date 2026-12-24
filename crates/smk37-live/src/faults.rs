use crate::cases::BUTTONS;

const ROWS: [(&str, usize); 5] = [("PAD", 16), ("K", 8), ("F", 4), ("L", 12), ("U", 25)];
const WHEELS: [&str; 2] = ["PITCH", "MOD"];

#[derive(Clone, Debug, PartialEq)]
pub enum Fault { Still(String), Exchange(String, String), Swallow(String) }

fn numbered(control: &str) -> Option<(&'static str, usize, usize)> {
    ROWS.iter().find_map(|(row, count)| control.strip_prefix(row)?.parse().ok().filter(|n| (1..=*count).contains(n)).map(|n| (*row, n, *count)))
}

pub fn neighbour(control: &str) -> Option<String> {
    if let Some((row, n, count)) = numbered(control) { return Some(format!("{row}{}", if n < count { n + 1 } else { n - 1 })); }
    let beside = |all: &[&str]| all.iter().position(|b| *b == control).map(|i| all[if i + 1 < all.len() { i + 1 } else { i - 1 }].to_string());
    beside(&WHEELS).or_else(|| beside(&BUTTONS.map(|b| b.0)))
}

pub fn is_one_of(control: &str, rows: &[&str]) -> bool { numbered(control).is_some_and(|(row, ..)| rows.contains(&row)) }
pub fn is_a_wheel(control: &str) -> bool { WHEELS.contains(&control) }
pub fn lets_go(control: &str) -> bool { numbered(control).is_some_and(|(row, ..)| matches!(row, "PAD" | "L" | "U")) || BUTTONS.iter().any(|b| b.0 == control) }

impl Fault {
    pub fn all_of(control: &str) -> Vec<Fault> {
        let exchanged = neighbour(control).map(|other| Fault::Exchange(control.into(), other));
        std::iter::once(Fault::Still(control.into())).chain(exchanged).chain(lets_go(control).then(|| Fault::Swallow(control.into()))).collect()
    }
    pub fn still(control: &str) -> Vec<Fault> { vec![Fault::Still(control.into())] }
    pub fn text(&self) -> String {
        match self {
            Fault::Still(one) => format!("still {one}"),
            Fault::Exchange(one, other) => format!("exchange {one} {other}"),
            Fault::Swallow(one) => format!("swallow {one}"),
        }
    }
    pub fn read(text: &str) -> Result<Fault, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let known = |control: &str| if neighbour(control).is_some() || control == "PEDAL" { Ok(control.to_string()) } else { Err(format!("no control is named {control}")) };
        match words[..] {
            ["still", one] => Ok(Fault::Still(known(one)?)),
            ["exchange", one, other] => Ok(Fault::Exchange(known(one)?, known(other)?)),
            ["swallow", one] if lets_go(one) => Ok(Fault::Swallow(one.into())),
            _ => Err(format!("\"{text}\" is no fault: still K4, exchange K4 K5 or swallow L1")),
        }
    }
    pub fn lets_through(&self, control: &str, down: bool) -> Option<String> {
        match self {
            Fault::Still(one) if one == control => None,
            Fault::Swallow(one) if one == control && !down => None,
            Fault::Exchange(one, other) if one == control => Some(other.clone()),
            Fault::Exchange(one, other) if other == control => Some(one.clone()),
            _ => Some(control.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_neighbour_is_of_the_same_kind_and_never_the_control_itself() {
        for (one, other) in [("K1", "K2"), ("K8", "K7"), ("F4", "F3"), ("PAD16", "PAD15"), ("L12", "L11"), ("U25", "U24"), ("KB", "FB"), ("REC", "PLAY"), ("PITCH", "MOD"), ("MOD", "PITCH")] { assert_eq!(neighbour(one).as_deref(), Some(other)); }
        for none in ["K9", "K0", "PEDAL", "X", "PAD"] { assert_eq!(neighbour(none), None, "{none}"); }
    }

    #[test]
    fn each_fault_touches_its_control_alone() {
        let through = |fault: &str, control: &str, down| Fault::read(fault).unwrap().lets_through(control, down);
        assert_eq!(through("still K4", "K4", true), None);
        assert_eq!(through("still K4", "K5", true).as_deref(), Some("K5"));
        assert_eq!([through("exchange K4 K5", "K4", true), through("exchange K4 K5", "K5", true), through("exchange K4 K5", "K6", true)].map(Option::unwrap), ["K5", "K4", "K6"]);
        assert_eq!(through("swallow L1", "L1", true).as_deref(), Some("L1"));
        assert_eq!(through("swallow L1", "L1", false), None);
    }

    #[test]
    fn what_is_written_is_read_back_and_nonsense_is_refused() {
        for control in ["K4", "PAD3", "L1", "KB", "PITCH", "PEDAL", "F2"] { for fault in Fault::all_of(control) { assert_eq!(Fault::read(&fault.text()), Ok(fault)); } }
        assert_eq!(["K4", "L1", "PEDAL"].map(|control| Fault::all_of(control).len()), [2, 3, 1]);
        for wrong in ["", "still", "still K9", "swallow K4", "exchange K4", "break K4"] { assert!(Fault::read(wrong).is_err(), "{wrong}"); }
    }
}
