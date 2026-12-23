use crate::builds::shelf;
use std::cell::Cell;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(200);
const HOLDS_WITHOUT_A_TOUCH: Duration = Duration::from_secs(600);
const MARK: &str = "playing-";
const OUR_NAME: &str = "smk37";
const HELD: &str = "held.txt";
const LOW_PRIORITY: i32 = 15;
const LETS_THEM_GO_ON: &str = r#"player=$1; mark=$2; held=$3; shift 3; from=$(date '+%F %T'); while kill -0 "$player" 2>/dev/null && [ -n "$(find "$mark" -mmin -10 2>/dev/null)" ]; do sleep 0.5; done; kill -CONT "$@" 2>/dev/null; echo "$from to $(date '+%F %T'): stopped while somebody played: $*" >> "$held""#;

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
        hold_the_older(&playing.0);
        playing
    }
    pub fn touched(&self) { let _ = std::fs::write(&self.0, ""); }
}

impl Drop for Playing {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
}

fn is_ours(program: &Path) -> bool { program.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.trim_end_matches(" (deleted)") == OUR_NAME) }

fn others() -> Vec<i32> {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|entry| {
        let id: i32 = entry.file_name().to_str()?.parse().ok()?;
        let ours = std::fs::read_link(entry.path().join("exe")).is_ok_and(|program| is_ours(&program));
        (ours && id as u32 != std::process::id() && !shelf().join(format!("{MARK}{id}")).exists()).then_some(id)
    }).collect()
}

fn hold_the_older(mark: &Path) {
    let ids = others();
    if ids.is_empty() { return; }
    let watcher = Command::new("sh").arg("-c").arg(LETS_THEM_GO_ON).arg("sh").arg(std::process::id().to_string()).arg(mark).arg(shelf().join(HELD)).args(ids.iter().map(i32::to_string))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    if watcher.is_err() { return; }
    for id in ids { unsafe { libc::kill(id, libc::SIGSTOP); } }
}

pub fn stand_back() {
    unsafe { if libc::getpriority(libc::PRIO_PROCESS, 0) < LOW_PRIORITY { libc::setpriority(libc::PRIO_PROCESS, 0, LOW_PRIORITY); } }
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
    let since = Instant::now();
    let mut waited = false;
    while somebody_plays(&shelf(), |id| Path::new("/proc").join(id).exists()) {
        if !SAID.swap(true, Ordering::Relaxed) { eprintln!("waiting: somebody plays on this computer"); }
        waited = true;
        std::thread::sleep(LOOKS_AGAIN_AFTER);
    }
    if waited { eprintln!("waited {:.0} s for somebody who played", since.elapsed().as_secs_f64()); }
    LOOKED.set(Some(Instant::now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_program_is_known_by_its_file_also_when_replaced() {
        assert!(is_ours(Path::new("/a/here/smk37")) && is_ours(Path::new("/a/here/smk37 (deleted)")));
        assert!(!is_ours(Path::new("/a/smk37-air")) && !is_ours(Path::new("/smk37/cargo")));
    }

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
