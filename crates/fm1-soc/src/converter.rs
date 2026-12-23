const NOT_WRITTEN: u64 = 0;
const MOST_KEPT: usize = 1000;
const BYTES_A_WORD: u32 = 4;
const WORDS_A_FRAME: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Miss { pub began: u64, pub address: u32, pub old_words: u32, pub words: u32 }

#[derive(Default)]
struct Half { address: u32, written: Vec<u64>, fed: bool }

#[derive(Default)]
pub struct Converter {
    halves: [Half; 2],
    older: usize,
    ended: u64,
    pub played: u64,
    pub before_the_first: u64,
    pub missed: u64,
    pub misses: Vec<Miss>,
}

impl Converter {
    pub fn wrote(&mut self, address: u32, now: u64) {
        for half in &mut self.halves {
            let word = (address.wrapping_sub(half.address) / BYTES_A_WORD) as usize;
            if let Some(at) = half.written.get_mut(word) { (*at, half.fed) = (now.max(NOT_WRITTEN + 1), true); }
        }
    }

    pub fn played(&mut self, address: u32, words: u32, began: u64, ended: u64) -> bool {
        if began != self.ended { self.halves = Default::default(); }
        self.ended = ended;
        self.played += 1;
        let known = self.halves.iter().position(|h| h.address == address && h.written.len() == words as usize);
        let Some(which) = known else {
            self.halves[self.older] = Half { address, written: vec![NOT_WRITTEN; words as usize], fed: false };
            self.older ^= 1;
            return true;
        };
        if !self.halves[which].fed { self.before_the_first += 1; return false; }
        let frames = (words as u64 / WORDS_A_FRAME).max(1);
        let read_at = |word: usize| began + word as u64 / WORDS_A_FRAME * (ended - began) / frames;
        let written = &mut self.halves[which].written;
        let old_words = written.iter().enumerate().filter(|&(word, &at)| at == NOT_WRITTEN || at > read_at(word)).count() as u32;
        written.fill(NOT_WRITTEN);
        if old_words > 0 {
            self.missed += 1;
            if self.misses.len() < MOST_KEPT { self.misses.push(Miss { began, address, old_words, words }); }
        }
        false
    }

    pub fn chip_reset(&mut self) {
        *self = Converter { played: self.played, before_the_first: self.before_the_first, missed: self.missed, misses: std::mem::take(&mut self.misses), ..Converter::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: u32 = 8;
    const LASTS: u64 = 400;
    const FIRST: u32 = 0x01c0_1000;

    fn half(n: u64) -> u32 { FIRST + n as u32 % 2 * WORDS * 4 }

    fn after(rounds: u64, write: impl Fn(u64, &mut Converter)) -> Converter {
        let mut c = Converter::default();
        for n in 0..rounds {
            c.played(half(n), WORDS, n * LASTS, (n + 1) * LASTS);
            write(n, &mut c);
        }
        c
    }

    fn all_words(c: &mut Converter, n: u64, at: u64) { for word in 0..WORDS { c.wrote(half(n) + 4 * word, at); } }

    #[test]
    fn a_half_written_while_the_other_plays_is_no_miss_whatever_it_holds() {
        assert_eq!(after(50, |n, c| all_words(c, n, (n + 1) * LASTS + 300)).missed, 0);
    }

    #[test]
    fn a_half_not_written_is_a_miss_each_time_it_plays() {
        let c = after(20, |n, c| if n != 10 { all_words(c, n, (n + 1) * LASTS + 300) });
        assert_eq!(c.misses, [Miss { began: 12 * LASTS, address: half(12), old_words: WORDS, words: WORDS }]);
    }

    #[test]
    fn one_word_left_out_is_a_miss() {
        let c = after(20, |n, c| for word in 0..WORDS { if n != 7 || word != 5 { c.wrote(half(n) + 4 * word, (n + 1) * LASTS + 9); } });
        assert_eq!((c.missed, c.misses[0].old_words, c.misses[0].began), (1, 1, 9 * LASTS));
    }

    #[test]
    fn a_word_written_after_the_converter_read_it_is_a_miss_and_one_just_before_is_not() {
        let step = LASTS / (WORDS as u64 / WORDS_A_FRAME);
        let chased = |behind: u64| {
            let mut c = Converter::default();
            c.played(half(0), WORDS, 0, LASTS);
            c.played(half(1), WORDS, LASTS, 2 * LASTS);
            for word in 0..WORDS { c.wrote(half(0) + 4 * word, 2 * LASTS + word as u64 / WORDS_A_FRAME * step + behind); }
            c.played(half(0), WORDS, 2 * LASTS, 3 * LASTS);
            c.missed
        };
        assert_eq!((chased(0), chased(1)), (0, 1));
    }

    #[test]
    fn a_buffer_the_firmware_has_not_begun_to_fill_is_told_apart() {
        let c = after(20, |n, c| if n >= 10 { all_words(c, n, (n + 1) * LASTS + 300) });
        assert_eq!((c.missed, c.before_the_first), (0, 10));
    }

    #[test]
    fn a_stopped_converter_begins_anew() {
        let mut c = after(4, |n, c| all_words(c, n, (n + 1) * LASTS + 300));
        c.played(half(0), WORDS, 100 * LASTS, 101 * LASTS);
        c.played(half(1), WORDS, 101 * LASTS, 102 * LASTS);
        assert_eq!(c.missed, 0);
    }
}
