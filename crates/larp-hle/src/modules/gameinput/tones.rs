//! A Steam Controller (2026)'s haptics as a speaker: tones written straight
//! to the controller, as Steam's "identify" ping is.
//!
//! SDL 3.4 sends this controller only its rumble report (0x80) and refuses
//! its other haptic output reports. SDL's development branch defines them
//! (`src/joystick/hidapi/steam/controller_structs.h`, from Valve): 0x81
//! pulse, 0x82 command, 0x83 LFO tone (side, gain in dB, frequency, length
//! in ms, LFO frequency and depth), 0x84 log sweep, 0x85 script. They go to
//! the same HID collection SDL reads the controller from: on the Puck
//! (`28DE:1304`), one interface per paired controller (2 to 5), its vendor
//! collection (usage page 0xFF00, 64-byte output reports). larp opens that
//! collection too, by the path SDL gives (`SDL_GetGamepadPath`), shared with
//! SDL and Steam, and writes the tone reports there.
//!
//! Test D9 (the owner, 2026-12-08, with a script writing these reports): a
//! 440 Hz tone on sides 0, 1 and 2, a 200 to 1600 Hz sweep, 180 Hz with a
//! 20 Hz wobble, and 1000 / 1200 Hz in turn were all heard and felt, in
//! both grips; sides 0 and 2 a little louder than side 1.
//!
//! The phone's sounds (the `Pad` group, see `haptics`) are played as these
//! tones ([`PhoneVoice`]): cut into 40 ms pieces, each a tone at the pitch
//! of its loudest partial and at its level.

use std::collections::VecDeque;

/// The LFO tone report's id, and its length with the id.
const LFO_TONE: u8 = 0x83;
const LFO_TONE_BYTES: usize = 10;
/// The side the tones are played on: both grips (test D9: felt in both, a
/// little louder than side 1).
const SIDE: u8 = 2;

/// The LFO tone report: a tone of `hz` for `ms` on `side`, at `gain_db`, its
/// level wobbling at `lfo_hz` by `lfo_depth` (0: none). Little-endian, as
/// the controller's other reports.
pub(super) fn lfo_tone(
    side: u8,
    gain_db: i8,
    hz: u16,
    ms: u16,
    lfo_hz: u16,
    lfo_depth: u8,
) -> [u8; LFO_TONE_BYTES] {
    let mut report = [0u8; LFO_TONE_BYTES];
    report[0] = LFO_TONE;
    report[1] = side;
    report[2] = gain_db.to_le_bytes()[0];
    report[3..5].copy_from_slice(&hz.to_le_bytes());
    report[5..7].copy_from_slice(&ms.to_le_bytes());
    report[7..9].copy_from_slice(&lfo_hz.to_le_bytes());
    report[9] = lfo_depth;
    report
}

/// A piece of the phone's sound, played as one tone: its length (ms).
pub(super) const VOICE_MS: u16 = 40;
/// The tones' pitches (Hz): a piece's pitch outside is moved by octaves
/// into them (test D9: 180 Hz was felt more than heard, 440 to 1600 Hz
/// heard).
const VOICE_LOW: f32 = 100.0;
const VOICE_HIGH: f32 = 2000.0;
/// Where a piece's pitch is looked for (Hz), before it is moved by octaves.
const SEARCH_LOW: f32 = 60.0;
const SEARCH_HIGH: f32 = 8000.0;
/// A piece at this level (a tone peaking at -6 dBFS) plays at 0 dB, test
/// D9's tones' level and the loudest the tones are played at.
const VOICE_FULL: f32 = 0.5;
/// The quietest tone (dB): a quieter piece plays nothing.
const VOICE_QUIETEST: f32 = -40.0;
/// Partials at least this share of the loudest one's level may be taken
/// for the pitch instead of it: the one nearest the last piece's pitch,
/// within [`VOICE_KEEP`] of it, so a sound whose two loudest partials are
/// close does not jump between them from piece to piece.
const VOICE_NEAR: f32 = 0.7;
const VOICE_KEEP: f32 = 1.06;
/// Pieces in hand before the first is played (one plays while the next
/// waits, so audio that arrives unevenly still plays evenly), and the most
/// kept (older ones are dropped: the tones lag the sound by at most this).
const VOICE_LEAD: usize = 2;
const VOICE_BEHIND: usize = 4;
/// The spectrum's length: a piece, padded.
const SPECTRUM: usize = 2048;

/// A tone for one piece of the phone's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VoiceTone {
    pub hz: u16,
    pub gain_db: i8,
}

/// The phone's sound as tones: the `Pad` group's samples cut into
/// [`VOICE_MS`] pieces, each played as one tone at the pitch of its loudest
/// partial and at its level, one after another at the pace they came.
pub(super) struct PhoneVoice {
    rate: f32,
    /// Samples per piece, and the piece being filled.
    length: usize,
    piece: Vec<f32>,
    /// Pieces cut and not yet played (`None`: a quiet one).
    ready: VecDeque<Option<VoiceTone>>,
    /// Seconds until the next piece is due; none while idle.
    due: Option<f32>,
    /// The last piece's pitch, before it was moved by octaves.
    last_hz: Option<f32>,
    /// A Hann window for a piece, the FFT's twiddles, and its buffers.
    window: Vec<f32>,
    twiddles: Vec<(f32, f32)>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl PhoneVoice {
    /// For samples at `rate` a second.
    pub(super) fn new(rate: u32) -> Self {
        let length = (rate as usize * usize::from(VOICE_MS) / 1000).clamp(64, SPECTRUM);
        let window = (0..length)
            .map(|i| {
                let phase = std::f64::consts::TAU * i as f64 / (length - 1) as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        let twiddles = (0..SPECTRUM / 2)
            .map(|k| {
                let (sin, cos) = (-std::f64::consts::TAU * k as f64 / SPECTRUM as f64).sin_cos();
                (cos as f32, sin as f32)
            })
            .collect();
        Self {
            rate: rate as f32,
            length,
            piece: Vec::with_capacity(length),
            ready: VecDeque::new(),
            due: None,
            last_hz: None,
            window,
            twiddles,
            re: vec![0.0; SPECTRUM],
            im: vec![0.0; SPECTRUM],
        }
    }

    /// Takes the next `samples`; each piece they complete is worked out at
    /// `volume` (times the level: 1 as it is).
    pub(super) fn push(&mut self, samples: &[f32], volume: f32) {
        for &sample in samples {
            self.piece.push(if sample.is_finite() { sample } else { 0.0 });
            if self.piece.len() == self.length {
                let tone = self.tone(volume);
                self.piece.clear();
                self.ready.push_back(tone);
                if self.ready.len() > VOICE_BEHIND {
                    self.ready.pop_front();
                }
            }
        }
    }

    /// The tone to play now, `dt` seconds after the last call, if one is
    /// due: one each [`VOICE_MS`], none for a quiet piece. When more than
    /// one is due (the caller was late), the last.
    pub(super) fn next(&mut self, dt: f32) -> Option<VoiceTone> {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let period = f32::from(VOICE_MS) / 1000.0;
        let Some(due) = self.due else {
            // Idle: quiet pieces are passed over, and the first tone waits
            // until the next piece is in hand too.
            while self.ready.front() == Some(&None) {
                self.ready.pop_front();
            }
            if self.ready.len() < VOICE_LEAD {
                return None;
            }
            self.due = Some(period);
            return self.ready.pop_front().flatten();
        };
        let mut due = due - dt;
        let mut tone = None;
        while due <= 0.0 {
            let Some(piece) = self.ready.pop_front() else {
                // The sound ran out (or came late): idle until it is back.
                self.due = None;
                return tone;
            };
            tone = piece;
            due += period;
        }
        self.due = Some(due);
        tone
    }

    /// The tone for the piece just filled: none when it is too quiet.
    fn tone(&mut self, volume: f32) -> Option<VoiceTone> {
        let count = self.piece.len() as f32;
        let mean = self.piece.iter().sum::<f32>() / count;
        let power = self.piece.iter().map(|s| (s - mean) * (s - mean)).sum::<f32>() / count;
        // The peak of a sine as strong.
        let level = (2.0 * power).sqrt() * volume.max(0.0);
        let gain = 20.0 * (level / VOICE_FULL).log10();
        if gain.is_nan() || gain < VOICE_QUIETEST {
            self.last_hz = None;
            return None;
        }
        for (at, (re, im)) in self.re.iter_mut().zip(self.im.iter_mut()).enumerate() {
            *re = self.piece.get(at).map_or(0.0, |s| (s - mean) * self.window[at]);
            *im = 0.0;
        }
        fft(&mut self.re, &mut self.im, &self.twiddles);
        let bin_hz = self.rate / SPECTRUM as f32;
        let low = ((SEARCH_LOW / bin_hz).ceil() as usize).max(2);
        let high = ((SEARCH_HIGH / bin_hz) as usize).min(SPECTRUM / 2 - 2);
        let level_at = |bin: usize| self.re[bin].hypot(self.im[bin]);
        let peaks: Vec<(usize, f32)> = (low..=high)
            .map(|bin| (bin, level_at(bin)))
            .filter(|&(bin, level)| level > 0.0 && level >= level_at(bin - 1) && level > level_at(bin + 1))
            .collect();
        let loudest = peaks.iter().map(|&(_, level)| level).fold(0.0, f32::max);
        let hz_at = |bin: usize| {
            // The peak between bins, from a parabola through the three
            // bins' log levels.
            let [a, b, c] = [bin - 1, bin, bin + 1].map(|at| (level_at(at) + 1e-12).ln());
            let bend = a - 2.0 * b + c;
            let shift = if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
            (bin as f32 + shift) * bin_hz
        };
        let mut hz = peaks.iter().find(|&&(_, level)| level == loudest).map(|&(bin, _)| hz_at(bin))?;
        if let Some(last) = self.last_hz {
            let near = peaks
                .iter()
                .filter(|&&(_, level)| level >= VOICE_NEAR * loudest)
                .map(|&(bin, _)| hz_at(bin))
                .min_by(|a, b| (a / last).ln().abs().total_cmp(&(b / last).ln().abs()));
            if let Some(near) = near
                && (near / last).max(last / near) <= VOICE_KEEP
            {
                hz = near;
            }
        }
        self.last_hz = Some(hz);
        let mut played = hz;
        while played > VOICE_HIGH {
            played /= 2.0;
        }
        while played < VOICE_LOW {
            played *= 2.0;
        }
        Some(VoiceTone { hz: played.round() as u16, gain_db: gain.min(0.0).round() as i8 })
    }
}

/// An in-place radix-2 FFT of `re` + i `im` (as long as `twiddles` times
/// two, a power of two), `twiddles` holding e^(-2 pi i k / n).
fn fft(re: &mut [f32], im: &mut [f32], twiddles: &[(f32, f32)]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        let step = n / len;
        for start in (0..n).step_by(len) {
            for k in 0..half {
                let (cos, sin) = twiddles[k * step];
                let (a, b) = (start + k, start + k + half);
                let tr = re[b] * cos - im[b] * sin;
                let ti = re[b] * sin + im[b] * cos;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

#[cfg(windows)]
pub(super) use port::TonePort;

#[cfg(windows)]
mod port {
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetPreparsedData,
        HidP_GetCaps,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        WriteFile,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use super::{LFO_TONE_BYTES, SIDE, lfo_tone};

    /// How long a write may take before it is given up: a tone is short.
    const WRITE_MS: u32 = 20;

    /// A Steam Controller (2026)'s HID collection, open for tone reports.
    pub(in super::super) struct TonePort {
        handle: HANDLE,
        event: HANDLE,
        /// The collection's output report length: each write is that long.
        length: usize,
    }

    impl TonePort {
        /// Opens the collection at `path` (as SDL names it), shared.
        pub(in super::super) fn open(path: &str) -> Result<TonePort, String> {
            let mut name: Vec<u16> = path.encode_utf16().collect();
            name.push(0);
            // SAFETY: a terminated path; no security attributes or template.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                // SAFETY: plain query.
                return Err(format!("cannot open it (error {})", unsafe { GetLastError() }));
            }
            let close = |why: String| {
                // SAFETY: opened above, closed once.
                unsafe { CloseHandle(handle) };
                Err(why)
            };
            let mut data = 0;
            // SAFETY: the device is open and `data` is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return close("no HID description".to_owned());
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released right after.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            // SAFETY: as above.
            unsafe { HidD_FreePreparsedData(data) };
            let length = usize::from(caps.OutputReportByteLength);
            if status != HIDP_STATUS_SUCCESS || length < LFO_TONE_BYTES {
                return close(format!("its output reports are {length} bytes"));
            }
            // SAFETY: a manual-reset event, not signalled, unnamed.
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if event.is_null() {
                return close("no event".to_owned());
            }
            Ok(TonePort { handle, event, length })
        }

        /// Plays a tone of `hz` for `ms` at `gain_db` on both grips; whether
        /// the report went out.
        pub(in super::super) fn tone(&self, gain_db: i8, hz: u16, ms: u16) -> bool {
            self.write(&lfo_tone(SIDE, gain_db, hz, ms, 0, 0))
        }

        /// Writes `report`, padded to the collection's output length,
        /// waiting at most [`WRITE_MS`].
        fn write(&self, report: &[u8]) -> bool {
            let mut buffer = vec![0u8; self.length];
            buffer[..report.len()].copy_from_slice(report);
            // SAFETY: plain data; only the event is set.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = self.event;
            let mut put = 0;
            // SAFETY: the buffer and `overlapped` outlive the write: every
            // way out below waits for it to end first.
            let started = unsafe {
                WriteFile(
                    self.handle,
                    buffer.as_ptr(),
                    buffer.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                return false;
            }
            // SAFETY: the write started above.
            if unsafe { GetOverlappedResultEx(self.handle, &overlapped, &mut put, WRITE_MS, 0) }
                != 0
            {
                return true;
            }
            // SAFETY: cancel the write and wait for it to end, so nothing
            // reads the buffer once we return.
            unsafe {
                CancelIoEx(self.handle, &overlapped);
                GetOverlappedResult(self.handle, &overlapped, &mut put, 1);
            }
            false
        }
    }

    impl Drop for TonePort {
        fn drop(&mut self) {
            // SAFETY: both opened in `open`, closed once.
            unsafe {
                CloseHandle(self.handle);
                CloseHandle(self.event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lfo_tone_report_is_laid_out_as_the_controller_reads_it() {
        assert_eq!(
            lfo_tone(2, -6, 440, 40, 20, 128),
            [0x83, 2, 0xfa, 0xb8, 0x01, 40, 0, 20, 0, 128],
            "id, side, gain (two's complement), Hz, ms, LFO Hz (little-endian), LFO depth"
        );
        assert_eq!(lfo_tone(0, 0, 1200, 1000, 0, 0)[3..7], [0xb0, 0x04, 0xe8, 0x03]);
    }

    const RATE: u32 = 48_000;
    /// A piece's samples at [`RATE`].
    const PIECE: usize = 1920;

    /// `samples` of the sum of sines (Hz, peak).
    fn sines(parts: &[(f32, f32)], samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                parts.iter().map(|&(hz, peak)| peak * (std::f32::consts::TAU * hz * t).sin()).sum()
            })
            .collect()
    }

    /// The tone `voice` works out for one piece of `parts` at `volume`.
    fn piece(voice: &mut PhoneVoice, parts: &[(f32, f32)], volume: f32) -> Option<VoiceTone> {
        voice.push(&sines(parts, PIECE), volume);
        voice.ready.pop_back().expect("a piece")
    }

    fn near(tone: Option<VoiceTone>, hz: u16, by: u16) -> bool {
        tone.is_some_and(|tone| tone.hz.abs_diff(hz) <= by)
    }

    #[test]
    fn the_fft_matches_a_plain_dft() {
        let n = 16;
        let twiddles: Vec<(f32, f32)> = (0..n / 2)
            .map(|k| {
                let (sin, cos) = (-std::f64::consts::TAU * k as f64 / n as f64).sin_cos();
                (cos as f32, sin as f32)
            })
            .collect();
        let signal: Vec<f32> = (0..n).map(|i| ((i * 7 + 3) % 11) as f32 - 5.0).collect();
        let (mut re, mut im) = (signal.clone(), vec![0.0; n]);
        fft(&mut re, &mut im, &twiddles);
        for k in 0..n {
            let (mut dr, mut di) = (0.0f64, 0.0f64);
            for (i, &x) in signal.iter().enumerate() {
                let angle = -std::f64::consts::TAU * (k * i) as f64 / n as f64;
                dr += f64::from(x) * angle.cos();
                di += f64::from(x) * angle.sin();
            }
            assert!((f64::from(re[k]) - dr).abs() < 1e-3 && (f64::from(im[k]) - di).abs() < 1e-3, "bin {k}");
        }
    }

    #[test]
    fn a_phone_tone_takes_its_piece_s_pitch_and_level() {
        let mut voice = PhoneVoice::new(RATE);
        assert_eq!(voice.length, PIECE, "40 ms at 48 kHz");
        let tone = piece(&mut voice, &[(440.0, 0.5)], 1.0);
        assert!(near(tone, 440, 2), "{tone:?}");
        assert_eq!(tone.map(|t| t.gain_db), Some(0), "-6 dBFS plays at 0 dB");
        let tone = piece(&mut voice, &[(440.0, 0.25)], 1.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(-6));
        let tone = piece(&mut voice, &[(440.0, 0.25)], 2.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(0), "the volume");
        let tone = piece(&mut voice, &[(440.0, 0.5)], 4.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(0), "never past 0 dB");
        assert!(near(piece(&mut voice, &[(1234.0, 0.5)], 1.0), 1234, 3));
        assert!(near(piece(&mut voice, &[(180.0, 0.5)], 1.0), 180, 3));
    }

    #[test]
    fn a_pitch_out_of_reach_is_moved_by_octaves() {
        let mut voice = PhoneVoice::new(RATE);
        assert!(near(piece(&mut voice, &[(3000.0, 0.5)], 1.0), 1500, 3), "a high beep, an octave down");
        let mut voice = PhoneVoice::new(RATE);
        assert!(near(piece(&mut voice, &[(70.0, 0.5)], 1.0), 140, 3), "a hum, an octave up");
    }

    #[test]
    fn the_loudest_partial_gives_the_pitch_and_a_close_second_keeps_the_last() {
        let mut voice = PhoneVoice::new(RATE);
        assert!(near(piece(&mut voice, &[(1000.0, 0.2), (1200.0, 0.4)], 1.0), 1200, 3));
        let mut voice = PhoneVoice::new(RATE);
        assert!(near(piece(&mut voice, &[(1000.0, 0.4), (1200.0, 0.2)], 1.0), 1000, 3));
        let tone = piece(&mut voice, &[(1000.0, 0.35), (1200.0, 0.4)], 1.0);
        assert!(near(tone, 1000, 3), "the 1000 Hz partial is close to the loudest: kept, {tone:?}");
        let tone = piece(&mut voice, &[(1000.0, 0.1), (1200.0, 0.4)], 1.0);
        assert!(near(tone, 1200, 3), "far quieter now: the loudest, {tone:?}");
    }

    #[test]
    fn a_quiet_piece_plays_nothing() {
        let mut voice = PhoneVoice::new(RATE);
        assert_eq!(piece(&mut voice, &[], 1.0), None, "silence");
        assert_eq!(piece(&mut voice, &[(440.0, 0.004)], 1.0), None, "below -40 dB");
        let tone = piece(&mut voice, &[(440.0, 0.006)], 1.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(-38));
        assert_eq!(piece(&mut voice, &[(440.0, 0.5)], 0.0), None, "volume 0");
    }

    #[test]
    fn the_tones_play_one_a_piece_after_a_lead() {
        let mut voice = PhoneVoice::new(RATE);
        voice.push(&sines(&[(500.0, 0.5)], PIECE), 1.0);
        assert_eq!(voice.next(0.0), None, "the next piece is not in hand yet");
        voice.push(&sines(&[(600.0, 0.5)], PIECE), 1.0);
        assert!(near(voice.next(0.001), 500, 3));
        assert_eq!(voice.next(0.039), None, "not yet due");
        assert!(near(voice.next(0.0015), 600, 3), "40 ms on");
        assert_eq!(voice.next(0.04), None, "ran out");
        assert_eq!(voice.due, None, "idle again");
        voice.push(&sines(&[(700.0, 0.5)], PIECE), 1.0);
        assert_eq!(voice.next(0.1), None, "waits for the lead again");
    }

    #[test]
    fn a_late_call_plays_the_last_piece_due() {
        let mut voice = PhoneVoice::new(RATE);
        for hz in [500.0, 600.0, 700.0, 800.0] {
            voice.push(&sines(&[(hz, 0.5)], PIECE), 1.0);
        }
        assert!(near(voice.next(0.0), 500, 3));
        assert!(near(voice.next(0.1), 700, 3), "600 and 700 were due: 700");
        assert!(near(voice.next(0.02), 800, 3), "on the old pace");
    }

    #[test]
    fn a_backlog_keeps_the_latest_pieces_and_quiet_ones_leave_gaps() {
        let mut voice = PhoneVoice::new(RATE);
        for hz in [300.0, 400.0, 500.0, 600.0, 700.0, 800.0] {
            voice.push(&sines(&[(hz, 0.5)], PIECE), 1.0);
        }
        assert_eq!(voice.ready.len(), VOICE_BEHIND);
        assert!(near(voice.next(0.0), 500, 3), "the oldest two were dropped");
        let mut voice = PhoneVoice::new(RATE);
        voice.push(&sines(&[], PIECE), 1.0);
        voice.push(&sines(&[(500.0, 0.5)], PIECE), 1.0);
        voice.push(&sines(&[], PIECE), 1.0);
        voice.push(&sines(&[(600.0, 0.5)], PIECE), 1.0);
        assert!(near(voice.next(0.0), 500, 3), "a quiet start is passed over");
        assert_eq!(voice.next(0.04), None, "a quiet piece: a gap");
        assert!(near(voice.next(0.04), 600, 3));
    }
}
