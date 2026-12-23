use crate::builds::shelf;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(200);
const HOLDS_WITHOUT_A_TOUCH: Duration = Duration::from_secs(600);
const MARK: &str = "playing-";

static THIS_ONE_PLAYS: AtomicBool = AtomicBool::new(false);
static SAID: AtomicBool = AtomicBool::new(false);
thread_local! { static LOOKED: Cell<Option<Instant>> = const { Cell::new(None) }; }

pub struct Playing(PathBuf);

impl Playing {
    pub fn begin() -> Playing {
        THIS_ONE_PLAYS.store(true, Ordering::Relaxed);
        let mark = shelf().join(format!("{MARK}{}", std::process::id()));
        let _ = std::fs::create_dir_all(shelf());
        let playing = Playing(mark);
        playing.touched();
        playing
    }
    pub fn touched(&self) { let _ = std::fs::write(&self.0, ""); }
}

impl Drop for Playing {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
}

fn somebody_plays(folder: &Path, lives: impl Fn(&str) -> bool) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_prefix(MARK)) else { return false };
        if !lives(id) { let _ = std::fs::remove_file(entry.path()); return false; }
        let touched = entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        touched.elapsed().map_or(true, |since| since < HOLDS_WITHOUT_A_TOUCH)
    })
}

pub fn give() {
    if THIS_ONE_PLAYS.load(Ordering::Relaxed) || LOOKED.get().is_some_and(|at| at.elapsed() < LOOKS_AGAIN_AFTER) { return; }
    while somebody_plays(&shelf(), |id| Path::new("/proc").join(id).exists()) {
        if !SAID.swap(true, Ordering::Relaxed) { eprintln!("waiting: somebody plays on this computer"); }
        std::thread::sleep(LOOKS_AGAIN_AFTER);
    }
    LOOKED.set(Some(Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_living_player_holds_the_others_back() {
        let folder = std::env::temp_dir().join(format!("smk37-right-of-way-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!somebody_plays(&folder, |_| true));
        std::fs::write(folder.join("playing-77"), "").unwrap();
        assert!(somebody_plays(&folder, |id| id == "77"));
        assert!(!somebody_plays(&folder, |_| false), "its process is gone");
        assert!(!somebody_plays(&folder, |_| true), "and so is its mark");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
