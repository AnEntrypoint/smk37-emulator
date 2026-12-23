use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};

const BLOCKS_WAITING: usize = 40;

pub struct SoundCard { give: Option<SyncSender<Vec<i16>>>, player: Child, pub dropped: u64 }

fn started() -> Result<Child, String> {
    let rate = crate::keyboard::WAV_RATE.to_string();
    let with = |program: &str, arguments: &[&str]| Command::new(program).args(arguments).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    with("aplay", &["-q", "-t", "raw", "-f", "S16_LE", "-c", "2", "-r", &rate, "--buffer-time=40000", "--period-time=10000", "-"])
        .or_else(|_| with("pw-cat", &["-p", "--raw", "--format", "s16", "--channels", "2", "--rate", &rate, "--latency", "20ms", "-"]))
        .map_err(|e| format!("no sound: neither aplay nor pw-cat starts ({e})"))
}

impl SoundCard {
    pub fn open() -> Result<SoundCard, String> {
        let mut player = started()?;
        let mut pipe = player.stdin.take().ok_or("no way to the sound card")?;
        let (give, take) = sync_channel::<Vec<i16>>(BLOCKS_WAITING);
        std::thread::spawn(move || for block in take {
            let bytes: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
            if pipe.write_all(&bytes).and_then(|_| pipe.flush()).is_err() { return; }
        });
        Ok(SoundCard { give: Some(give), player, dropped: 0 })
    }

    pub fn play(&mut self, samples: Vec<i16>) {
        if samples.is_empty() { return; }
        if let Some(Err(TrySendError::Full(_))) = self.give.as_ref().map(|g| g.try_send(samples)) { self.dropped += 1; }
    }
}

impl Drop for SoundCard {
    fn drop(&mut self) {
        self.give = None;
        let _ = self.player.wait();
    }
}
