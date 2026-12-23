#[derive(Default)]
pub struct Turns {
    fed_at: Option<u64>,
    pub longest: u64,
    pub longest_ended_at: u64,
}

impl Turns {
    pub fn fed(&mut self, now: u64) {
        let turn = self.fed_at.replace(now).map_or(0, |before| now - before);
        if turn > self.longest { (self.longest, self.longest_ended_at) = (turn, now); }
    }

    pub fn restart(&mut self) { self.fed_at = None; }

    pub fn forget(&mut self) { (self.longest, self.longest_ended_at) = (0, 0); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_turn_lies_between_two_feeds_and_not_across_a_restart() {
        let mut t = Turns::default();
        for now in [10, 30, 90, 100] { t.fed(now); }
        assert_eq!((t.longest, t.longest_ended_at), (60, 90));
        t.forget();
        t.restart();
        t.fed(1000);
        t.fed(1005);
        assert_eq!((t.longest, t.longest_ended_at), (5, 1005));
    }
}
