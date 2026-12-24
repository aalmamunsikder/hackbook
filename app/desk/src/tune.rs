//! A few seconds of music, so that the person can say whether they hear it. Made here from plain tones: it is nobody's song.

const RATE: u32 = 44_100;
/// Seconds between two tones, and how long one rings.
const STEP: f64 = 0.4;
const RING: f64 = 2.2;
/// C, G, A minor and F, one tone after the other, and C to end with.
const TONES: [f64; 17] = [
    261.63, 329.63, 392.0, 523.25, 196.0, 293.66, 392.0, 493.88, 220.0, 261.63, 329.63, 440.0, 174.61, 261.63, 349.23, 440.0, 523.25,
];

/// A WAV file with one channel, which both sides play.
pub fn wav() -> Vec<u8> {
    let seconds = STEP * TONES.len() as f64 + RING;
    let count = (seconds * f64::from(RATE)) as usize;
    let mut sound = vec![0.0_f64; count];
    for (i, tone) in TONES.iter().enumerate() {
        let start = (i as f64 * STEP * f64::from(RATE)) as usize;
        let long = (RING * f64::from(RATE)) as usize;
        for (n, place) in sound.iter_mut().skip(start).take(long).enumerate() {
            let t = n as f64 / f64::from(RATE);
            // It begins softly, so that nothing clicks, and fades out like a string.
            let loud = (t / 0.008).min(1.0) * (-2.4 * t).exp() * (1.0 - t / RING);
            let turn = std::f64::consts::TAU * tone * t;
            *place += loud * (turn.sin() + 0.35 * (2.0 * turn).sin() + 0.12 * (3.0 * turn).sin());
        }
    }
    let most = sound.iter().fold(0.0_f64, |most, value| most.max(value.abs())).max(1e-9);
    let bytes = u32::try_from(count * 2).unwrap_or(0);
    let mut file = Vec::with_capacity(44 + count * 2);
    file.extend(b"RIFF");
    file.extend((36 + bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    for half in [1_u16, 1] {
        file.extend(half.to_le_bytes());
    }
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    for half in [2_u16, 16] {
        file.extend(half.to_le_bytes());
    }
    file.extend(b"data");
    file.extend(bytes.to_le_bytes());
    // Not at full volume: somebody may wear headphones.
    file.extend(sound.iter().flat_map(|value| ((value / most * 0.5 * f64::from(i16::MAX)) as i16).to_le_bytes()));
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_a_whole_file_and_never_loud() {
        let file = wav();
        assert_eq!((&file[..4], &file[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        let long = u32::from_le_bytes(file[40..44].try_into().unwrap());
        assert_eq!(file.len(), 44 + long as usize);
        assert!((8..=10).contains(&(long / RATE / 2)), "{}", long / RATE / 2);
        let values: Vec<i16> = file[44..].chunks_exact(2).map(|two| i16::from_le_bytes([two[0], two[1]])).collect();
        let most = values.iter().map(|value| value.unsigned_abs()).max().unwrap();
        assert!((16_000..=16_400).contains(&most), "{most}");
        assert!(values[0] == 0 && values.last().unwrap().abs() < 40);
    }
}
