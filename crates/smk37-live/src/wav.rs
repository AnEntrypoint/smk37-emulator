pub fn file(samples: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = [&b"RIFF"[..], &(36 + bytes).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes(), &channels.to_le_bytes(), &rate.to_le_bytes(),
        &(rate * channels as u32 * 2).to_le_bytes(), &(channels * 2).to_le_bytes(), &16u16.to_le_bytes(), b"data", &bytes.to_le_bytes()].concat();
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}
