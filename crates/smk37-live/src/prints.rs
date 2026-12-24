use crate::hear::{Sound, MEASURES};
use serde_json::{json, Value};

const COURSE_PARTS: usize = 16;
const COLOUR_APART_DB: f32 = 1.5;
const COURSE_APART_DB: f32 = 2.0;
const QUIETEST_DB: f64 = -60.0;
const FREE: [(&str, f64); 8] = [("level", 1.0), ("brightness", 0.15), ("pitch", 0.1), ("repeats", 0.0), ("time", 10.0), ("length", 60.0), ("width", 2.0), ("movement", 1.0)];

pub fn print(of: &Sound, side: &Sound) -> Value {
    let rounded = |v: f32| (v * 100.0).round() as f64 / 100.0;
    let measures: serde_json::Map<String, Value> = MEASURES.iter().map(|m| (m.0.to_string(), json!(of.measure(m.0, side).map(rounded)))).collect();
    let part = of.0.len().div_ceil(COURSE_PARTS).max(1);
    let course: Vec<f64> = of.0.chunks(part).map(|c| rounded(Sound::plain(c.to_vec()).loudness()).max(QUIETEST_DB)).collect();
    json!({"silent": of.silent(), "measures": measures, "colour": of.colour().into_iter().map(rounded).collect::<Vec<_>>(), "course": course})
}

fn apart(a: &Value, b: &Value) -> f32 {
    let numbers = |v: &Value| v.as_array().map(|all| all.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).unwrap_or_default();
    let (a, b) = (numbers(a), numbers(b));
    if a.is_empty() || a.len() != b.len() { return f32::MAX; }
    (a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f64>() / a.len() as f64) as f32
}

pub fn changed(was: &Value, is: &Value) -> Vec<String> {
    if was["silent"] != is["silent"] { return vec![if is["silent"] == true { "now it is silent".into() } else { "it was silent".into() }]; }
    if is["silent"] == true { return vec![]; }
    let units = |name: &str| MEASURES.iter().find(|m| m.0 == name).map_or("", |m| m.1);
    let mut told: Vec<String> = FREE.iter().filter_map(|(name, free)| match (was["measures"][name].as_f64(), is["measures"][name].as_f64()) {
        (Some(a), Some(b)) if (a - b).abs() > *free => Some(format!("{name} {a:.2} to {b:.2} {}", units(name))),
        (Some(a), None) => Some(format!("{name} was {a:.2} {}, now none", units(name))),
        (None, Some(b)) => Some(format!("{name} was none, now {b:.2} {}", units(name))),
        _ => None,
    }).collect();
    let (colour, course) = (apart(&was["colour"], &is["colour"]), apart(&was["course"], &is["course"]));
    if colour > COLOUR_APART_DB { told.push(format!("colour {colour:.1} dB apart")); }
    if course > COURSE_APART_DB { told.push(format!("level along the time {course:.1} dB apart")); }
    told
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hear::RATE;
    use std::f32::consts::TAU;

    fn played(hz: f32, size: f32, falls: f32) -> Sound {
        Sound::plain((0..RATE as usize).map(|i| { let t = i as f32 / RATE; size * (-t * falls).exp() * ((TAU * hz * t).sin() + (TAU * 3.0 * hz * t).sin() / 3.0) }).collect())
    }
    fn of(sound: &Sound) -> Value { print(sound, &Sound::plain(vec![0.0; sound.0.len()])) }

    #[test]
    fn the_same_sound_is_unchanged_and_each_change_is_named() {
        let was = of(&played(262.0, 0.2, 3.0));
        assert_eq!(changed(&was, &was), Vec::<String>::new());
        assert_eq!(changed(&was, &of(&played(262.0, 0.21, 3.0))), Vec::<String>::new());
        for (sound, word) in [(played(262.0, 0.1, 3.0), "level"), (played(277.0, 0.2, 3.0), "pitch"), (played(262.0, 0.2, 9.0), "length")] {
            let told = changed(&was, &of(&sound));
            assert!(told.iter().any(|t| t.starts_with(word)), "{word}: {told:?}");
        }
        assert_eq!(changed(&was, &of(&played(262.0, 0.0, 3.0))), ["now it is silent"]);
        assert_eq!(changed(&of(&played(262.0, 0.0, 3.0)), &was), ["it was silent"]);
    }

    #[test]
    fn every_measure_has_its_freedom() { assert_eq!(FREE.map(|f| f.0), MEASURES.map(|m| m.0)); }
}
