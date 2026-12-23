use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub fn each<T: Sync, R: Send>(players: usize, items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<Result<R, String>> {
    let (next, done) = (AtomicUsize::new(0), Mutex::new(vec![]));
    let take = || { let i = next.fetch_add(1, Ordering::Relaxed); items.get(i).map(|item| (i, item)) };
    std::thread::scope(|scope| for _ in 0..players.min(items.len()).max(1) {
        scope.spawn(|| while let Some((i, item)) = take() {
            let out = catch_unwind(AssertUnwindSafe(|| work(item))).map_err(crate::reason);
            done.lock().unwrap().push((i, out));
        });
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn answers_keep_the_order_and_a_panic_stays_with_its_item() {
        let out = super::each(3, &[1, 2, 3, 4], |n| if *n == 3 { panic!("three") } else { n * 2 });
        assert_eq!(out, [Ok(2), Ok(4), Err("three".into()), Ok(8)]);
        assert!(super::each(3, &[0u8; 0], |n| *n).is_empty());
    }
}
