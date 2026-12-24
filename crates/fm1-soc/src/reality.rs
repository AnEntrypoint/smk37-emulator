#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reality {
    pub bounce_us: u32,
    pub release_travel_us: u32,
    pub diodes: bool,
    pub noise: u16,
    pub fader_ends: (u16, u16),
    pub pad_leak: u16,
    pub pad_rest: u16,
    pub limited_write_lands: bool,
    pub limits_interrupt_core_0: bool,
}

impl Default for Reality {
    fn default() -> Self {
        Reality { bounce_us: 0, release_travel_us: 0, diodes: true, noise: 0, fader_ends: (0, 1023), pad_leak: 0, pad_rest: 0, limited_write_lands: false, limits_interrupt_core_0: false }
    }
}

impl Reality {
    pub fn worn() -> Self {
        Reality { bounce_us: 900, release_travel_us: 6000, diodes: true, noise: 3, fader_ends: (7, 1014), pad_leak: 12, pad_rest: 30, limited_write_lands: false, limits_interrupt_core_0: false }
    }

    pub fn noisy(&self, level: u16, now: u64, input: u64) -> u16 {
        let spread = self.noise as i64;
        if spread == 0 { return level; }
        let wobble = (mix(now, input) % (2 * spread as u64 + 1)) as i64 - spread;
        (level as i64 + wobble).clamp(0, 1023) as u16
    }
}

pub fn mix(a: u64, b: u64) -> u64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ x >> 32
}

pub fn bouncing(closed: bool, contact: u8, since_us: u64, bounce_us: u32) -> bool {
    if since_us >= bounce_us as u64 { return closed; }
    let calmer = since_us * 4 / bounce_us.max(1) as u64;
    let roll = mix(contact as u64, since_us / 90) & 7;
    if roll > calmer { !closed } else { closed }
}

pub fn ghosts(selected_columns: u32, closed: &[u8]) -> u32 {
    let (mut columns, mut rows) = (selected_columns, 0u32);
    loop {
        let before = (columns, rows);
        for &code in closed {
            let (column, row) = (1u32 << (code >> 4), 1u32 << (code & 15));
            if columns & column != 0 { rows |= row; }
            if rows & row != 0 { columns |= column; }
        }
        if (columns, rows) == before { return rows; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_corners_of_a_square_show_the_fourth_without_diodes() {
        let held = [0x10, 0x20, 0x21];
        assert_eq!(ghosts(1 << 1, &held), 0b11);
        assert_eq!(ghosts(1 << 1, &[0x10, 0x21]), 0b01);
    }

    #[test]
    fn a_contact_settles_when_its_bounce_is_over() {
        assert!(bouncing(true, 5, 900, 900));
        assert!((0..900).any(|us| !bouncing(true, 5, us, 900)));
        assert!((0..900).any(|us| bouncing(true, 5, us, 900)));
    }
}
