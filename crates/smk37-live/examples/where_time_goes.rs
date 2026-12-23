use smk37_live::builds::Build;
use smk37_live::keyboard::{Keyboard, Setup};
use smk37_live::steps::{self, Player};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const MOST: usize = 200_000;
static PLACES: [AtomicU64; MOST] = [const { AtomicU64::new(0) }; MOST];
static COUNT: AtomicUsize = AtomicUsize::new(0);

extern "C" fn sample(_: libc::c_int, _: *mut libc::siginfo_t, context: *mut libc::c_void) {
    let at = unsafe { (*(context as *const libc::ucontext_t)).uc_mcontext.gregs[libc::REG_RIP as usize] } as u64;
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    if n < MOST { PLACES[n].store(at, Ordering::Relaxed); }
}

fn begin() {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = sample as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
        libc::sigaction(libc::SIGPROF, &action, std::ptr::null_mut());
        let each = libc::timeval { tv_sec: 0, tv_usec: 1000 };
        libc::setitimer(libc::ITIMER_PROF, &libc::itimerval { it_interval: each, it_value: each }, std::ptr::null_mut());
    }
}

fn end() { unsafe { libc::setitimer(libc::ITIMER_PROF, &std::mem::zeroed(), std::ptr::null_mut()); } }

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let build = Build::of(Some(&a[1])).unwrap();
    let steps = steps::read(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
    let mut k = Keyboard::on(&build.package, None, Setup::default()).unwrap();
    let mut player = Player::into(std::path::Path::new("/tmp"));
    let mut next = 0;
    begin();
    while k.microseconds() < steps.last().unwrap().at_us {
        while next < steps.len() && steps[next].at_us <= k.microseconds() {
            if matches!(steps[next].words[0].as_str(), "key" | "button" | "analog" | "knob" | "velocity") { player.step(&mut k, &steps[next]).unwrap(); }
            next += 1;
        }
        k.run_until(k.microseconds() + 1000).unwrap();
    }
    end();
    let me = std::env::current_exe().unwrap();
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let base = maps.lines().find(|l| l.ends_with(&me.to_string_lossy().to_string())).and_then(|l| u64::from_str_radix(l.split('-').next()?, 16).ok()).unwrap();
    let names = String::from_utf8(std::process::Command::new("nm").arg("-C").arg("--defined-only").arg(&me).output().unwrap().stdout).unwrap();
    let mut functions: Vec<(u64, &str)> = names.lines().filter_map(|l| { let mut w = l.splitn(3, ' '); let at = u64::from_str_radix(w.next()?, 16).ok()?; matches!(w.next()?, "t" | "T").then_some(())?; Some((at, w.next()?)) }).collect();
    functions.sort();
    let last = functions.last().unwrap().0 + 0x10000;
    let count = COUNT.load(Ordering::Relaxed).min(MOST);
    let mut by: HashMap<&str, usize> = HashMap::new();
    for p in &PLACES[..count] {
        let at = p.load(Ordering::Relaxed).wrapping_sub(base);
        let name = if at < last { functions[..functions.partition_point(|f| f.0 <= at)].last().map_or("?", |f| f.1) } else { "compiled code or a library" };
        *by.entry(name).or_default() += 1;
    }
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_by_key(|b| std::cmp::Reverse(b.1));
    println!("{count} samples of a millisecond");
    for (name, n) in by.iter().take(40) { println!("{:5.1} % {name}", *n as f64 * 100.0 / count as f64); }
}
