use std::time::{Duration, Instant};

const FORGIVEN_LAG: Duration = Duration::from_millis(60);
const AHEAD_US: u64 = 1000;

pub struct Pace {
    pub speed: f64,
    pub lag_ms: f64,
    pub time_lost_ms: f64,
    pub slips: u64,
    real_zero: Instant,
    emulated_zero: u64,
    window: (Instant, u64),
}

impl Pace {
    pub fn from(emulated_us: u64) -> Pace {
        let now = Instant::now();
        Pace { speed: 0.0, lag_ms: 0.0, time_lost_ms: 0.0, slips: 0, real_zero: now, emulated_zero: emulated_us, window: (now, emulated_us) }
    }

    pub fn behind_in_all_ms(&self) -> f64 { self.time_lost_ms + self.lag_ms }

    pub fn hold_back(&self, emulated_us: u64) {
        let real_us = self.real_zero.elapsed().as_micros() as u64;
        let ran_us = emulated_us - self.emulated_zero;
        if ran_us >= real_us + AHEAD_US { std::thread::sleep(Duration::from_micros(ran_us - real_us - AHEAD_US / 2)); }
    }

    pub fn measure(&mut self, emulated_us: u64) {
        let lag = self.real_zero.elapsed().saturating_sub(Duration::from_micros(emulated_us - self.emulated_zero));
        self.lag_ms = lag.as_secs_f64() * 1000.0;
        if lag > FORGIVEN_LAG {
            self.time_lost_ms += std::mem::take(&mut self.lag_ms);
            self.slips += 1;
            self.real_zero = Instant::now();
            self.emulated_zero = emulated_us;
        }
        let since = self.window.0.elapsed();
        if since > Duration::from_secs(1) {
            self.speed = (emulated_us - self.window.1) as f64 / since.as_micros() as f64;
            self.window = (Instant::now(), emulated_us);
        }
    }
}
