use crate::keyboard::Keyboard;
use crate::midi::Unpacker;
use crate::pace::Pace;
use crate::partner::{Partner, Refusal};
use crate::tie::{Tie, Way};

const LINK_WITHIN_MS: u64 = 20_000;
const PATIENCE_MS: u64 = 3000;
const GOODBYE_WITHIN_MS: u64 = 10_000;
const RESTARTED_WITHIN_MS: u64 = 60_000;
const LOOP_EMPTY: u8 = 0;
const LOOP_FINISHING: u8 = 2;
const LOOP_PLAYS: u8 = 3;

pub struct RealPartner { tie: Tie, pace: Option<Pace>, unpacker: Unpacker, on: bool, checked_empty: bool, top: u64, trouble: Option<String>, loss: f64, restart: Option<String>, occupied: bool }

fn state_named(word: &str) -> u8 { match word { "records" => 1, "plays" => LOOP_PLAYS, "mutes" => 4, _ => LOOP_EMPTY } }
fn state_in_words(state: u8) -> &'static str { ["is empty", "records", "is finishing", "plays", "is muted"].get(state as usize).copied().unwrap_or("is in an unknown state") }

impl RealPartner {
    pub fn new(way: Way, loss: f64, restart: Option<String>) -> RealPartner { RealPartner { tie: Tie::new(way), pace: None, unpacker: Unpacker::default(), on: false, checked_empty: false, top: 0, trouble: None, loss, restart, occupied: false } }

    fn wait_for(&mut self, k: &mut Keyboard, ms: u64, mut done: impl FnMut(&Tie) -> bool) -> bool {
        for _ in 0..ms {
            if done(&self.tie) { return true; }
            k.wait(1);
            let at = k.microseconds() / 1000;
            self.step(k, at);
        }
        false
    }

    fn somebody_plays(&self) -> bool { self.tie.loops.is_some_and(|all| all.iter().any(|s| *s != LOOP_EMPTY)) }

    fn link(&mut self, k: &mut Keyboard) -> Result<u64, Refusal> {
        self.on = true;
        if !k.m.soc.radio.on { let _ = k.bluetooth_visible(); }
        if !self.wait_for(k, LINK_WITHIN_MS, |t| t.linked() && t.loops.is_some()) { return Err(Refusal::Wrong(format!("no link within {} s: {}", LINK_WITHIN_MS / 1000, self.tie.trouble))); }
        self.not_occupied()?;
        self.trouble = None;
        Ok(500)
    }

    fn not_occupied(&self) -> Result<(), Refusal> {
        if self.occupied { Err(Refusal::NotHere("the MC-420 already has loops; nothing is played over them".into())) } else { Ok(()) }
    }

    fn restarted(&mut self, k: &mut Keyboard) -> Result<u64, Refusal> {
        let command = self.restart.clone().ok_or_else(|| Refusal::NotHere("no --restart command to restart the MC-420 with".into()))?;
        let goodbyes = self.tie.down.of("BYE");
        let mut running = std::process::Command::new("sh").arg("-c").arg(&command).spawn().map_err(|e| format!("{command}: {e}"))?;
        self.wait_for(k, GOODBYE_WITHIN_MS, |t| !t.linked());
        if self.tie.down.of("BYE") == goodbyes { return Err("the MC-420 restarted without a goodbye".to_string().into()); }
        let mut ended = None;
        self.wait_for(k, RESTARTED_WITHIN_MS, |_| { ended = running.try_wait().ok().flatten(); ended.is_some() });
        if !ended.is_some_and(|e| e.success()) { return Err(format!("{command}: {ended:?}").into()); }
        self.link(k)?;
        if self.somebody_plays() { return Err("the MC-420 has loops after its restart".into()); }
        Ok(500)
    }
}

impl Partner for RealPartner {
    fn by_radio(&self) -> bool { true }
    fn join(&mut self) { self.on = true; }
    fn keyboard_restarts(&mut self) { self.pace = None; self.unpacker = Unpacker::default(); }
    fn top(&self) -> u64 { self.top }
    fn hear(&mut self, _: &mut Keyboard, _: &[u8]) {}

    fn step(&mut self, k: &mut Keyboard, _: u64) -> Vec<Vec<u8>> {
        k.m.soc.radio.central.loss = self.loss;
        let now = k.microseconds();
        let pace = self.pace.get_or_insert_with(|| Pace::from(now));
        pace.hold_back(now);
        pace.measure(now);
        let heard = std::mem::take(&mut k.radio_heard);
        if self.on { self.tie.exchange(&mut k.m.soc, heard.iter().map(|h| &h.bytes[..])); }
        if !self.checked_empty && self.tie.loops.is_some() {
            self.checked_empty = true;
            if self.somebody_plays() {
                self.occupied = true;
                self.on = false;
                self.tie.leave(&mut k.m.soc);
            }
        }
        if self.checked_empty && !self.tie.linked() && self.on { self.trouble.get_or_insert_with(|| self.tie.trouble.clone()); }
        heard.iter().flat_map(|h| self.unpacker.feed(&h.bytes)).collect()
    }

    fn line(&mut self, k: &mut Keyboard, at: u64, w: &[String]) -> Result<u64, Refusal> {
        self.not_occupied()?;
        match w[1].as_str() {
            "on" => self.link(k),
            "restarts" => self.restarted(k),
            "off" => { self.on = false; self.tie.leave(&mut k.m.soc); Ok(0) }
            "loop" => {
                let pad = w[2].parse::<usize>().ok().filter(|p| (1..=20).contains(p)).ok_or("there are 20 loops")? - 1;
                let closing = w[3] == "closes";
                let wanted = if closing { LOOP_PLAYS } else { state_named(&w[3]) };
                let within = if closing { w[5].parse::<u64>().unwrap_or(0) + PATIENCE_MS } else { PATIENCE_MS };
                let state = |t: &Tie| t.loops.map_or(LOOP_EMPTY, |l| l[pad]);
                let mut finishing = false;
                if !self.wait_for(k, within, |t| { finishing |= state(t) == LOOP_FINISHING; state(t) == wanted }) {
                    return Err(Refusal::Wrong(format!("the MC-420 says loop {} {}{}", pad + 1, state_in_words(state(&self.tie)), self.trouble.as_ref().map(|t| format!("; the link broke: {t}")).unwrap_or_default())));
                }
                if closing { self.top = k.microseconds() / 1000; }
                Ok((k.microseconds() / 1000).saturating_sub(at).min(100))
            }
            other => Err(Refusal::NotHere(format!("a real MC-420 cannot be told \"{other}\""))),
        }
    }
}
