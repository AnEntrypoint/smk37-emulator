use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

const LONGEST_SECONDS: u32 = 1800;
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn undisturbed<R>(work: impl FnOnce() -> R) -> R {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    work()
}

pub fn in_a_copy_of_this_process(work: impl FnOnce() -> String) -> Result<String, String> {
    let mut ends = [0i32; 2];
    let child = {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 { return Err(format!("no pipe: {}", std::io::Error::last_os_error())); }
        let child = unsafe { libc::fork() };
        if child == 0 {
            drop(alone);
            unsafe {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                libc::alarm(LONGEST_SECONDS);
                libc::close(ends[0]);
            }
            let answer = catch_unwind(AssertUnwindSafe(work)).unwrap_or_default();
            let mut out = unsafe { std::fs::File::from_raw_fd(ends[1]) };
            let whole = !answer.is_empty() && out.write_all(answer.as_bytes()).is_ok();
            drop(out);
            unsafe { libc::_exit(!whole as i32) }
        }
        unsafe { libc::close(ends[1]) };
        child
    };
    let mut answer = String::new();
    let read = unsafe { std::fs::File::from_raw_fd(ends[0]) }.read_to_string(&mut answer);
    if child < 0 { return Err("this process cannot be copied".into()); }
    let mut status = 0;
    while unsafe { libc::waitpid(child, &mut status, 0) } < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {}
    if status != 0 || read.is_err() { return Err(format!("the copy ended without an answer, status {status:#x}")); }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_changes_nothing_here_and_its_end_is_told() {
        let mut here = vec![1, 2, 3];
        let there = in_a_copy_of_this_process(|| { here.push(4); format!("{here:?}") });
        assert_eq!(there.unwrap(), "[1, 2, 3, 4]");
        assert_eq!(here, [1, 2, 3]);
        assert!(in_a_copy_of_this_process(|| panic!("no")).is_err());
        assert_eq!(in_a_copy_of_this_process(|| in_a_copy_of_this_process(|| "inner".into()).unwrap()).unwrap(), "inner");
        let long = in_a_copy_of_this_process(|| "x".repeat(1_000_000)).unwrap();
        assert_eq!(long.len(), 1_000_000);
    }
}
