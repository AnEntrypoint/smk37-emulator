use crate::agreement::{differences, status, truth, Side, Told};
use crate::keyboard::Keyboard;
use crate::midi::Unpacker;
use crate::pace::Pace;
use crate::partner::{Partner, Refusal};
use crate::tie::{Tie, Way, LOOPS};

const LINK_WITHIN_MS: u64 = 20_000;
const PATIENCE_MS: u64 = 3000;
const AGREE_WITHIN_MS: u64 = 5000;
const GOODBYE_WITHIN_MS: u64 = 10_000;
const RESTARTED_WITHIN_MS: u64 = 60_000;
const LOOP_EMPTY: u8 = 0;
const LOOP_FINISHING: u8 = 2;
const LOOP_PLAYS: u8 = 3;

pub struct RealPartner { tie: Tie, pace: Option<Pace>, unpacker: Unpacker, on: bool, checked_empty: bool, top: u64, trouble: Option<String>, poor: Poor, restart: Option<String>, told: Option<Told>, host: String, occupied: bool, behind_when_told: [f64; LOOPS], behind_when_linked: f64 }

const WORTH_SAYING_MS: f64 = 100.0;

#[derive(Clone, Copy, Default)]
pub struct Poor { pub loss: f64, pub stalls: f64 }

fn state_named(word: &str) -> u8 { match word { "records" => 1, "plays" => LOOP_PLAYS, "mutes" => 4, _ => LOOP_EMPTY } }
fn state_in_words(state: u8) -> &'static str { ["is empty", "records", "is finishing", "plays", "is muted"].get(state as usize).copied().unwrap_or("is in an unknown state") }

impl RealPartner {
    pub fn new(way: Way, poor: Poor, restart: Option<String>, told: Option<Told>) -> RealPartner { let host = way.address.rsplit_once(':').map_or("127.0.0.1", |a| a.0).to_string(); RealPartner { tie: Tie::new(way), pace: None, unpacker: Unpacker::default(), on: false, checked_empty: false, top: 0, trouble: None, poor, restart, told, host, occupied: false, behind_when_told: [0.0; LOOPS], behind_when_linked: 0.0 } }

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
        self.behind_when_linked = self.behind();
        Ok(500)
    }

    fn not_occupied(&self) -> Result<(), Refusal> {
        if self.occupied { Err(Refusal::NotHere("the MC-420 already has loops; nothing is played over them".into())) } else { Ok(()) }
    }

    fn behind(&self) -> f64 { self.pace.as_ref().map_or(0.0, Pace::behind_in_all_ms) }

    fn without_our_delay(&self, mut side: Side) -> Side {
        let parts_a_ms = side.tempo / 60_000.0 * 64.0;
        let behind = self.behind();
        for (l, then) in side.loops.iter_mut().zip(self.behind_when_told) { l.place = l.place.map(|p| (p + (behind - then) * parts_a_ms).rem_euclid(l.length.max(1) as f64)); }
        side
    }

    fn agrees(&mut self, k: &mut Keyboard) -> Result<u64, Refusal> {
        let told = self.told.ok_or_else(|| Refusal::NotHere("symbols.txt does not say where the keyboard keeps what it was told, see tools/told.sh".into()))?;
        let began = k.microseconds() / 1000;
        let mut found = vec![];
        for _ in 0..AGREE_WITHIN_MS / 250 {
            found = match told.read(k) { Ok(side) => differences(&self.without_our_delay(side), &truth(&status(&self.host)?)?), Err(why) => vec![why] };
            if found.is_empty() { return Ok(0); }
            self.wait_for(k, 250, |_| false);
        }
        let lost = self.behind() - self.behind_when_linked;
        let slow = if lost > WORTH_SAYING_MS { format!("; this computer fell {lost:.0} ms behind since the link began, which a real keyboard never does") } else { String::new() };
        Err(format!("{} (after {} ms{slow})", found.join("; "), k.microseconds() / 1000 - began).into())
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
    fn in_real_time(&self) -> bool { true }
    fn join(&mut self) { self.on = true; }
    fn keyboard_restarts(&mut self) { self.pace = None; self.behind_when_told = [0.0; LOOPS]; self.behind_when_linked = 0.0; self.unpacker = Unpacker::default(); }
    fn top(&self) -> u64 { self.top }
    fn hear(&mut self, _: &mut Keyboard, _: &[u8]) {}

    fn step(&mut self, k: &mut Keyboard, _: u64) -> Vec<Vec<u8>> {
        (k.m.soc.radio.central.loss, k.m.soc.radio.central.stalls) = (self.poor.loss, self.poor.stalls);
        let now = k.microseconds();
        let pace = self.pace.get_or_insert_with(|| Pace::from(now));
        pace.hold_back(now);
        pace.measure(now);
        let heard = std::mem::take(&mut k.radio_heard);
        if self.on { self.tie.exchange(&mut k.m.soc, heard.iter().map(|h| &h.bytes[..])); }
        let behind = self.behind();
        for n in self.tie.places_told.drain(..) { self.behind_when_told[n] = behind; }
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
            "agrees" => self.agrees(k),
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