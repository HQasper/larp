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
//! of the note playing (moved by octaves into 500 to 1000 Hz) and at the
//! piece's level, sent every 40 ms and lasting 80 ms, each replacing the
//! last. `LARP_PHONE_RECORD` (a
//! `.wav` path) writes the sounds and the tones made of them down
//! ([`Recorder`]).
//!
//! Test D11 (the owner, with a script writing these reports, the game
//! closed): one 440 Hz tone of 1 s, then the same second as 25 tones of
//! 40 ms each sent as the last ended ("a little rough / fluttering"), then
//! as 25 tones of 80 ms sent every 40 ms ("as good as" the one tone); four
//! notes as 40 ms tones were rougher than as one tone each. A tone sent
//! while one plays seems to take its place: overlapping tones join without
//! a gap, back-to-back ones leave one whenever a report comes late.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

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

/// A piece of the phone's sound: its length (ms), one tone each.
pub(super) const VOICE_MS: u16 = 40;
/// How long each tone is asked to last (ms): two pieces, so the next one,
/// sent a piece later, takes its place before it ends (test D11).
pub(super) const VOICE_HOLD_MS: u16 = 80;
/// The tones play every note in one octave, from this pitch (Hz) to twice
/// it: a note is moved by octaves into it. The ring's tune and bass are
/// about 260 to 530 Hz (the first recording), which test D9 found more felt
/// than heard below 440 Hz; and a note's octave is the least sure thing
/// found (its own partials an octave or two up are often louder), while
/// the note itself (C, E, F, G) is what makes the tune. In one octave a
/// slip of an octave is no jump at all.
const VOICE_OCTAVE: f32 = 500.0;
/// Where partials are looked for (Hz).
const SEARCH_LOW: f32 = 60.0;
const SEARCH_HIGH: f32 = 8000.0;
/// The partials a note is found from: the loudest [`PARTIALS`], down to
/// [`PARTIAL_RANGE`] (a share of the loudest's level, -40 dB).
const PARTIALS: usize = 24;
const PARTIAL_RANGE: f32 = 0.01;
/// A note's strength: its partial and those at 2 to [`HARMONICS`] times its
/// pitch, each within [`HARMONIC_TOLERANCE`] of it, added. So a note whose
/// fourth harmonic is louder than itself (the ring's notes as they are
/// struck) is still found at its own pitch, and a chord's root takes the
/// partials of the notes an octave or a fifth above it.
const HARMONICS: usize = 8;
const HARMONIC_TOLERANCE: f32 = 0.025;
/// A note struck: at least [`ONSET_RISE`] times as strong as in the piece
/// before, and at least [`ONSET_SHARE`] of the strongest note's strength.
/// The tune is what is struck; a chord or bass under it holds.
const ONSET_RISE: f32 = 2.0;
const ONSET_SHARE: f32 = 0.4;
/// The note playing goes on while it is at least this share of the
/// strongest note's strength and nothing new is struck.
const NOTE_KEEP: f32 = 0.25;
/// Two pitches this close (a ratio) are the same note from piece to piece.
const SAME_NOTE: f32 = 0.03;
/// Pitches an octave or two from the note playing, which a note's own
/// partials and a chord's root and octave give from piece to piece, keep
/// the note playing while it lasts (the octave up is the same note to the
/// ear), as the first recording showed single pieces jumping there.
const OCTAVES: [f32; 4] = [0.25, 0.5, 2.0, 4.0];
/// The tones' level. A piece at [`VOICE_FULL_DBFS`] or louder (as strong
/// as a tone peaking there) plays at 0 dB, test D9's tones' level and the
/// loudest the tones are played at; below that, each 2 dB quieter plays
/// 1 dB quieter ([`VOICE_SLOPE`]), so the quiet parts still come through
/// the controller's small actuators; below [`VOICE_FLOOR_DBFS`], nothing.
/// Test D10 (-6 dBFS at 0 dB, dB for dB): too quiet; the loudest piece in
/// each 30 s was -19 to -43 dBFS, most near -29.
const VOICE_FULL_DBFS: f32 = -24.0;
const VOICE_SLOPE: f32 = 0.5;
const VOICE_FLOOR_DBFS: f32 = -60.0;
/// Pieces in hand before the first is played (one plays while the next
/// waits, so audio that arrives unevenly still plays evenly), and the most
/// kept (older ones are dropped: the tones lag the sound by at most this).
const VOICE_LEAD: usize = 2;
const VOICE_BEHIND: usize = 4;
/// The spectrum's length: 85 ms around the piece's middle (its neighbours'
/// halves too), so partials 12 Hz apart are told apart (the ring's notes
/// near 260 Hz are 15 Hz apart). A piece is worked out once the next one
/// is in, 40 ms later.
const SPECTRUM: usize = 4096;

/// A tone for one piece of the phone's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VoiceTone {
    pub hz: u16,
    pub gain_db: i8,
}

/// What a piece was found to be: its level (dBFS, as a sine as strong),
/// the note playing (Hz, as found), and its tone (none: too quiet).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    dbfs: f32,
    note: Option<f32>,
    tone: Option<VoiceTone>,
}

/// The phone's sound as tones: the `Pad` group's samples cut into
/// [`VOICE_MS`] pieces, each played as one tone at the pitch of the note
/// playing (in one octave, [`VOICE_OCTAVE`]) and at its level, one after
/// another at the pace they came. The note is the one last struck, while it lasts, else the
/// strongest ([`ONSET_RISE`], [`NOTE_KEEP`]); a note's strength is its
/// harmonics' ([`HARMONICS`]). The first recording of the phone (test D11)
/// showed why: the ring is a tune over a bass and chords, each note struck
/// with its fourth harmonic louder than itself, and the loudest partial of
/// each piece jumped between the bass, the chord and those harmonics.
pub(super) struct PhoneVoice {
    rate: f32,
    /// Samples per piece, and the piece being filled.
    length: usize,
    piece: Vec<f32>,
    /// Pieces cut and not yet played (`None`: a quiet one).
    ready: VecDeque<Option<VoiceTone>>,
    /// Seconds until the next piece is due; none while idle.
    due: Option<f32>,
    /// The note playing, the note that took the strongest's place in the
    /// last piece without being struck (it plays once it does again), and
    /// the last piece's notes and their strengths.
    note: Option<f32>,
    pending: Option<f32>,
    notes: Vec<(f32, f32)>,
    /// The last three pieces' samples (the middle one is worked out), a
    /// Hann window [`SPECTRUM`] long, the FFT's twiddles, and its buffers.
    recent: Vec<f32>,
    window: Vec<f32>,
    twiddles: Vec<(f32, f32)>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// Where the pieces are written down, while they are.
    recorder: Option<Recorder>,
}

impl PhoneVoice {
    /// For samples at `rate` a second.
    pub(super) fn new(rate: u32) -> Self {
        let length = (rate as usize * usize::from(VOICE_MS) / 1000).clamp(64, SPECTRUM);
        let window = (0..SPECTRUM)
            .map(|i| {
                let phase = std::f64::consts::TAU * i as f64 / (SPECTRUM - 1) as f64;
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
            note: None,
            pending: None,
            notes: Vec::new(),
            recent: vec![0.0; 3 * length],
            window,
            twiddles,
            re: vec![0.0; SPECTRUM],
            im: vec![0.0; SPECTRUM],
            recorder: None,
        }
    }

    /// Writes each piece that is not silent, and what it made, to `recorder`.
    pub(super) fn record(&mut self, recorder: Recorder) {
        self.recorder = Some(recorder);
    }

    /// Takes the next `samples`; each piece they complete lets the one
    /// before be worked out, at `volume` (times the level: 1 as it is).
    pub(super) fn push(&mut self, samples: &[f32], volume: f32) {
        for &sample in samples {
            self.piece.push(if sample.is_finite() { sample } else { 0.0 });
            if self.piece.len() == self.length {
                let length = self.length;
                self.recent.copy_within(length.., 0);
                self.recent[2 * length..].copy_from_slice(&self.piece);
                let piece = self.analyse(volume);
                if let Some(recorder) = &mut self.recorder
                    && piece.dbfs >= RECORD_QUIETEST
                    && !recorder.write(&self.recent[length..2 * length], &piece)
                {
                    self.recorder = None;
                }
                self.piece.clear();
                self.ready.push_back(piece.tone);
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

    /// The middle one of the last three pieces, worked out at `volume`.
    fn analyse(&mut self, volume: f32) -> Piece {
        let piece = &self.recent[self.length..2 * self.length];
        let count = piece.len() as f32;
        let mean = piece.iter().sum::<f32>() / count;
        let power = piece.iter().map(|s| (s - mean) * (s - mean)).sum::<f32>() / count;
        // The peak of a sine as strong.
        let dbfs = 20.0 * (2.0 * power).sqrt().log10();
        let quiet = Piece { dbfs, note: None, tone: None };
        if dbfs.is_nan() || dbfs < VOICE_FLOOR_DBFS || volume.is_nan() || volume <= 0.0 {
            self.note = None;
            self.pending = None;
            self.notes.clear();
            return quiet;
        }
        let gain = ((dbfs - VOICE_FULL_DBFS) * VOICE_SLOPE + 20.0 * volume.log10()).min(0.0);
        let partials = self.partials();
        let notes: Vec<(f32, f32)> =
            partials.iter().map(|&(hz, _)| (hz, strength(hz, &partials))).collect();
        let Some(&strongest) = notes.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            self.note = None;
            self.pending = None;
            self.notes.clear();
            return quiet;
        };
        let same = |a: f32, b: f32| (a / b - 1.0).abs() <= SAME_NOTE;
        let before = |hz: f32| {
            self.notes.iter().filter(|&&(at, _)| same(at, hz)).map(|&(_, s)| s).fold(0.0, f32::max)
        };
        let struck = notes
            .iter()
            .filter(|&&(hz, s)| s >= ONSET_SHARE * strongest.1 && s >= ONSET_RISE * before(hz))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let held = self
            .note
            .and_then(|playing| {
                notes.iter().filter(|&&(hz, _)| same(hz, playing)).max_by(|a, b| a.1.total_cmp(&b.1))
            })
            .filter(|&&(_, s)| s >= NOTE_KEEP * strongest.1)
            .map(|&(hz, _)| hz);
        let octave = |hz: f32, of: f32| OCTAVES.iter().any(|&times| same(hz, of * times));
        let (note, pending) = match (struck, held) {
            // Struck an octave or two off the note playing: the same note.
            (Some(&(hz, _)), Some(playing)) if octave(hz, playing) => (playing, None),
            (Some(&(hz, _)), _) => (hz, None),
            (None, Some(playing)) => (playing, None),
            // The note playing has faded: the strongest takes its place
            // once it is the strongest twice running.
            (None, None) => match self.note {
                Some(last) if !self.pending.is_some_and(|p| same(p, strongest.0)) => {
                    (last, Some(strongest.0))
                }
                _ => (strongest.0, None),
            },
        };
        self.note = Some(note);
        self.pending = pending;
        self.notes = notes;
        let mut played = note;
        while played >= 2.0 * VOICE_OCTAVE {
            played /= 2.0;
        }
        while played < VOICE_OCTAVE {
            played *= 2.0;
        }
        Piece {
            dbfs,
            note: Some(note),
            tone: Some(VoiceTone { hz: played.round() as u16, gain_db: gain.round() as i8 }),
        }
    }

    /// The partials of the [`SPECTRUM`] samples around the middle piece's
    /// middle (Hz, level): the loudest [`PARTIALS`] down to
    /// [`PARTIAL_RANGE`] of the loudest.
    fn partials(&mut self) -> Vec<(f32, f32)> {
        // Where the window starts in `recent`: before it, zeros (a piece
        // shorter than half the window).
        let first = (self.length + self.length / 2) as isize - (SPECTRUM / 2) as isize;
        let sample = |at: usize| {
            usize::try_from(first + at as isize).ok().and_then(|i| self.recent.get(i)).copied().unwrap_or(0.0)
        };
        let mean = (0..SPECTRUM).map(sample).sum::<f32>() / SPECTRUM as f32;
        for at in 0..SPECTRUM {
            self.re[at] = (sample(at) - mean) * self.window[at];
            self.im[at] = 0.0;
        }
        fft(&mut self.re, &mut self.im, &self.twiddles);
        let bin_hz = self.rate / SPECTRUM as f32;
        let low = ((SEARCH_LOW / bin_hz).ceil() as usize).max(2);
        let high = ((SEARCH_HIGH / bin_hz) as usize).min(SPECTRUM / 2 - 2);
        let level_at = |bin: usize| self.re[bin].hypot(self.im[bin]);
        let mut peaks: Vec<(usize, f32)> = (low..=high)
            .map(|bin| (bin, level_at(bin)))
            .filter(|&(bin, level)| level > 0.0 && level >= level_at(bin - 1) && level > level_at(bin + 1))
            .collect();
        peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
        let loudest = peaks.first().map_or(0.0, |&(_, level)| level);
        peaks.truncate(PARTIALS);
        peaks
            .into_iter()
            .filter(|&(_, level)| level >= PARTIAL_RANGE * loudest)
            .map(|(bin, level)| {
                // The peak between bins, from a parabola through the three
                // bins' log levels.
                let [a, b, c] = [bin - 1, bin, bin + 1].map(|at| (level_at(at) + 1e-12).ln());
                let bend = a - 2.0 * b + c;
                let shift = if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
                ((bin as f32 + shift) * bin_hz, level)
            })
            .collect()
    }
}

/// A note at `hz`'s strength among `partials` (Hz, level): its own partial
/// and those at 2 to [`HARMONICS`] times its pitch, the loudest within
/// [`HARMONIC_TOLERANCE`] of each, added.
fn strength(hz: f32, partials: &[(f32, f32)]) -> f32 {
    (1..=HARMONICS)
        .map(|k| {
            let at = hz * k as f32;
            partials
                .iter()
                .filter(|&&(partial, _)| (partial / at - 1.0).abs() <= HARMONIC_TOLERANCE)
                .map(|&(_, level)| level)
                .fold(0.0, f32::max)
        })
        .sum()
}

/// Pieces quieter than this (dBFS) are not written down: silence between
/// the phone's sounds.
const RECORD_QUIETEST: f32 = -90.0;
/// The most pieces written down: three minutes.
const RECORD_PIECES: u32 = 4500;

/// The phone's sound and the tones made of it, written down to work the
/// tones out from: each piece that is not silent goes to a WAV file (one
/// channel, 16 bits), and a line for it to a CSV file beside it (the piece,
/// seconds since the recording began, its level, the note found, the
/// tone's pitch and gain), at most [`RECORD_PIECES`].
pub(super) struct Recorder {
    wav: File,
    csv: File,
    rate: u32,
    pieces: u32,
    /// Bytes of samples written.
    data: u32,
    began: Instant,
}

impl Recorder {
    /// Starts `wav` and the CSV file beside it (`.csv`), for samples at
    /// `rate` a second; any there are replaced.
    pub(super) fn create(wav: &Path, rate: u32) -> std::io::Result<Recorder> {
        let mut file = File::create(wav)?;
        file.write_all(&wav_header(rate, 0))?;
        let mut csv = File::create(wav.with_extension("csv"))?;
        csv.write_all(b"piece,seconds,level_dbfs,note_hz,tone_hz,gain_db\r\n")?;
        Ok(Recorder { wav: file, csv, rate, pieces: 0, data: 0, began: Instant::now() })
    }

    /// Writes `samples` and what they made; false once it is full or a
    /// write failed (it stops then).
    fn write(&mut self, samples: &[f32], piece: &Piece) -> bool {
        if self.pieces >= RECORD_PIECES {
            return false;
        }
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
            .collect();
        let written = (|| -> std::io::Result<()> {
            self.wav.seek(SeekFrom::End(0))?;
            self.wav.write_all(&bytes)?;
            self.data += bytes.len() as u32;
            // The sizes kept right after each piece: the game may end at any time.
            self.wav.seek(SeekFrom::Start(0))?;
            self.wav.write_all(&wav_header(self.rate, self.data))?;
            let number = |n: Option<f32>| n.map(|n| format!("{n:.1}")).unwrap_or_default();
            write!(
                self.csv,
                "{},{:.3},{:.1},{},{},{}\r\n",
                self.pieces,
                self.began.elapsed().as_secs_f32(),
                piece.dbfs,
                number(piece.note),
                piece.tone.map(|t| t.hz.to_string()).unwrap_or_default(),
                piece.tone.map(|t| t.gain_db.to_string()).unwrap_or_default(),
            )
        })();
        self.pieces += 1;
        match written {
            Ok(()) if self.pieces < RECORD_PIECES => true,
            Ok(()) => {
                tracing::info!("host pads: the phone recording is full (three minutes of sound)");
                false
            }
            Err(e) => {
                tracing::warn!(error = %e, "host pads: the phone recording stopped, a write failed");
                false
            }
        }
    }
}

/// A WAV file's header: one channel of 16-bit samples at `rate`, `data`
/// bytes of them.
pub(super) fn wav_header(rate: u32, data: u32) -> [u8; 44] {
    let mut header = [0u8; 44];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&1u16.to_le_bytes());
    header[24..28].copy_from_slice(&rate.to_le_bytes());
    header[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
    header[32..34].copy_from_slice(&2u16.to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data.to_le_bytes());
    header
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
pub(super) use port::{TonePort, ask_feature, send_feature};

#[cfg(windows)]
mod port {
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetFeature,
        HidD_GetPreparsedData, HidD_SetFeature, HidP_GetCaps,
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

    /// Reads of an answer to a feature request, 5 ms apart.
    const ANSWER_READS: u32 = 10;

    /// Sends `request` (its report number first) to the HID collection at
    /// `path` as a feature report, and reads feature reports of the same
    /// number back until one has `request`'s command (its second byte), on
    /// a handle of its own, opened for this and closed after: the answer,
    /// the collection's feature report length long.
    pub(in super::super) fn ask_feature(path: &str, request: &[u8]) -> Result<Vec<u8>, String> {
        if request.len() < 2 {
            return Err("no command".to_owned());
        }
        with_feature(path, request, |handle, buffer| {
            for _ in 0..ANSWER_READS {
                buffer.fill(0);
                buffer[0] = request[0];
                let length = buffer.len() as u32;
                // SAFETY: the buffer is the collection's feature report length.
                let read = unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), length) };
                if read && buffer[1] == request[1] {
                    return Ok(buffer.clone());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(format!("no answer in {ANSWER_READS} reads"))
        })
    }

    /// Sends `report` (its report number first) to the HID collection at
    /// `path` as a feature report, on a handle of its own, opened for this
    /// and closed after.
    pub(in super::super) fn send_feature(path: &str, report: &[u8]) -> Result<(), String> {
        with_feature(path, report, |_, _| Ok(()))
    }

    /// Opens the collection at `path`, sends `report` as a feature report
    /// (padded to its feature report length), then hands the handle and the
    /// buffer to `then`, and closes the handle.
    fn with_feature<T>(
        path: &str,
        report: &[u8],
        then: impl FnOnce(HANDLE, &mut Vec<u8>) -> Result<T, String>,
    ) -> Result<T, String> {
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
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: plain query.
            return Err(format!("cannot open it (error {})", unsafe { GetLastError() }));
        }
        let answer = (|| {
            let mut data = 0;
            // SAFETY: the device is open and `data` is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return Err("no HID description".to_owned());
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released right after.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            // SAFETY: as above.
            unsafe { HidD_FreePreparsedData(data) };
            let length = usize::from(caps.FeatureReportByteLength);
            if status != HIDP_STATUS_SUCCESS || length < report.len() {
                return Err(format!("its feature reports are {length} bytes"));
            }
            let mut buffer = vec![0u8; length];
            buffer[..report.len()].copy_from_slice(report);
            // SAFETY: the buffer is `length` bytes, the collection's feature report length.
            if !unsafe { HidD_SetFeature(handle, buffer.as_ptr().cast(), length as u32) } {
                // SAFETY: plain query.
                return Err(format!("it refused the report (error {})", unsafe { GetLastError() }));
            }
            then(handle, &mut buffer)
        })();
        // SAFETY: opened above, closed once.
        unsafe { CloseHandle(handle) };
        answer
    }

    /// A Steam Controller (2026)'s HID collection, open for tone reports
    /// (and the phone's PCM stream, `pcm`).
    pub(in super::super) struct TonePort {
        handle: HANDLE,
        event: HANDLE,
        /// The collection's output report length: each write is that long.
        length: usize,
    }

    // SAFETY: the handles are the process's, usable from any thread; one
    // thread at a time owns the port.
    unsafe impl Send for TonePort {}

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
            self.write_report(&lfo_tone(SIDE, gain_db, hz, ms, 0, 0))
        }

        /// The collection's output report length (bytes).
        pub(in super::super) fn output_length(&self) -> usize {
            self.length
        }

        /// Writes `report` (at most [`Self::output_length`] bytes), padded
        /// to the collection's output length, waiting at most [`WRITE_MS`].
        pub(in super::super) fn write_report(&self, report: &[u8]) -> bool {
            if report.len() > self.length {
                return false;
            }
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

    /// A sine's peak at `dbfs`.
    fn peak(dbfs: f32) -> f32 {
        10f32.powf(dbfs / 20.0)
    }

    /// `samples` of the sum of sines (Hz, peak) from sample `from` on.
    fn sines_from(parts: &[(f32, f32)], from: usize, samples: usize) -> Vec<f32> {
        (from..from + samples)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                parts.iter().map(|&(hz, peak)| peak * (std::f32::consts::TAU * hz * t).sin()).sum()
            })
            .collect()
    }

    /// The tones `voice` makes of `samples`, a piece each (in order).
    fn tones_of(voice: &mut PhoneVoice, samples: &[f32], volume: f32) -> Vec<Option<VoiceTone>> {
        voice.ready.clear();
        voice.push(samples, volume);
        voice.ready.drain(..).collect()
    }

    /// The tone a fresh voice plays for a steady sound of `parts` at
    /// `volume`, once the sound fills the window.
    fn piece(parts: &[(f32, f32)], volume: f32) -> Option<VoiceTone> {
        let mut voice = PhoneVoice::new(RATE);
        *tones_of(&mut voice, &sines(parts, 3 * PIECE), volume).last().expect("three pieces")
    }

    fn near(tone: Option<VoiceTone>, hz: u16, by: u16) -> bool {
        tone.is_some_and(|tone| tone.hz.abs_diff(hz) <= by)
    }

    /// A tone of `hz` at 0 dB, put straight among the pieces cut.
    fn ready(hz: u16) -> Option<VoiceTone> {
        Some(VoiceTone { hz, gain_db: 0 })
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
    fn a_phone_tone_plays_its_note_in_one_octave_at_its_level() {
        let voice = PhoneVoice::new(RATE);
        assert_eq!(voice.length, PIECE, "40 ms at 48 kHz");
        let tone = piece(&[(440.0, peak(-24.0))], 1.0);
        assert!(near(tone, 880, 3), "A4 an octave up, in 500 to 1000 Hz: {tone:?}");
        assert_eq!(tone.map(|t| t.gain_db), Some(0), "-24 dBFS plays at 0 dB");
        let tone = piece(&[(440.0, peak(-36.0))], 1.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(-6), "12 dB quieter plays 6 dB quieter");
        let tone = piece(&[(440.0, peak(-36.0))], 2.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(0), "the volume: 6 dB louder");
        let tone = piece(&[(440.0, peak(-36.0))], 0.5);
        assert_eq!(tone.map(|t| t.gain_db), Some(-12), "the volume: 6 dB quieter");
        let tone = piece(&[(440.0, 0.5)], 2.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(0), "never past 0 dB");
        assert!(near(piece(&[(180.0, 0.5)], 1.0), 720, 4), "two octaves up");
        assert!(near(piece(&[(1482.0, 0.5)], 1.0), 741, 3), "a beep, an octave down");
    }

    #[test]
    fn every_pitch_is_moved_by_octaves_into_one() {
        assert!(near(piece(&[(3000.0, 0.5)], 1.0), 750, 3), "a high beep, two octaves down");
        assert!(near(piece(&[(70.0, 0.5)], 1.0), 560, 3), "a hum, three octaves up");
        assert!(near(piece(&[(999.0, 0.5)], 1.0), 999, 3), "the top of the octave stays");
        assert!(near(piece(&[(1001.0, 0.5)], 1.0), 501, 3), "just past it: an octave down");
    }

    #[test]
    fn a_note_is_found_at_its_own_pitch_though_its_harmonic_is_louder() {
        // The ring's notes as they are struck: the fourth harmonic louder.
        let tone = piece(&[(352.0, 0.3), (1408.0, 0.5)], 1.0);
        assert!(near(tone, 704, 4), "F4, not its harmonic: {tone:?}");
        // A chord's root takes its octave and fifth.
        let tone = piece(&[(262.0, 0.3), (524.0, 0.25), (786.0, 0.2)], 1.0);
        assert!(near(tone, 524, 4), "C4: {tone:?}");
    }

    #[test]
    fn a_struck_note_plays_while_it_lasts_over_a_held_bass() {
        let bass = [(262.0, 0.3), (524.0, 0.15)];
        let both = [(262.0, 0.3), (524.0, 0.15), (392.0, 0.25), (784.0, 0.12)];
        let mut voice = PhoneVoice::new(RATE);
        let first = tones_of(&mut voice, &sines_from(&bass, 0, 4 * PIECE), 1.0);
        assert_eq!(first[0], None, "the piece before the sound");
        assert!(first[1..].iter().all(|&t| near(t, 524, 4)), "the bass: {first:?}");
        let struck = tones_of(&mut voice, &sines_from(&both, 4 * PIECE, 4 * PIECE), 1.0);
        assert!(struck[1..].iter().all(|&t| near(t, 784, 4)), "G4 struck and held: {struck:?}");
        let gone = tones_of(&mut voice, &sines_from(&bass, 8 * PIECE, 4 * PIECE), 1.0);
        assert!(near(*gone.last().unwrap(), 524, 4), "the bass again once G4 ends: {gone:?}");
    }

    #[test]
    fn a_quiet_piece_plays_nothing() {
        assert_eq!(piece(&[], 1.0), None, "silence");
        assert_eq!(piece(&[(440.0, peak(-61.0))], 1.0), None, "below -60 dBFS");
        let tone = piece(&[(440.0, peak(-58.0))], 1.0);
        assert_eq!(tone.map(|t| t.gain_db), Some(-17), "-60 dBFS and up still play");
        assert_eq!(piece(&[(440.0, 0.5)], 0.0), None, "volume 0");
    }

    #[test]
    fn the_tones_play_one_a_piece_after_a_lead() {
        let mut voice = PhoneVoice::new(RATE);
        voice.ready.push_back(ready(500));
        assert_eq!(voice.next(0.0), None, "the next piece is not in hand yet");
        voice.ready.push_back(ready(600));
        assert!(near(voice.next(0.001), 500, 0));
        assert_eq!(voice.next(0.039), None, "not yet due");
        assert!(near(voice.next(0.0015), 600, 0), "40 ms on");
        assert_eq!(voice.next(0.04), None, "ran out");
        assert_eq!(voice.due, None, "idle again");
        voice.ready.push_back(ready(700));
        assert_eq!(voice.next(0.1), None, "waits for the lead again");
    }

    #[test]
    fn a_late_call_plays_the_last_piece_due() {
        let mut voice = PhoneVoice::new(RATE);
        voice.ready.extend([ready(500), ready(600), ready(700), ready(800)]);
        assert!(near(voice.next(0.0), 500, 0));
        assert!(near(voice.next(0.1), 700, 0), "600 and 700 were due: 700");
        assert!(near(voice.next(0.02), 800, 0), "on the old pace");
    }

    #[test]
    fn a_backlog_keeps_the_latest_pieces_and_quiet_ones_leave_gaps() {
        let mut voice = PhoneVoice::new(RATE);
        voice.push(&sines(&[(440.0, 0.5)], 6 * PIECE), 1.0);
        assert_eq!(voice.ready.len(), VOICE_BEHIND, "the oldest dropped");
        let mut voice = PhoneVoice::new(RATE);
        voice.ready.extend([None, ready(500), None, ready(600)]);
        assert!(near(voice.next(0.0), 500, 0), "a quiet start is passed over");
        assert_eq!(voice.next(0.04), None, "a quiet piece: a gap");
        assert!(near(voice.next(0.04), 600, 0));
    }

    /// The notes `PhoneVoice` finds in a WAV file of the phone's sounds (as
    /// `LARP_PHONE_RECORD` writes them; 48 kHz, one channel, 16 bits), from
    /// piece `LARP_PHONE_FROM` (default 0) for `LARP_PHONE_PIECES` (default
    /// 100), one line a piece: to try the note finding on the real sounds.
    #[test]
    #[ignore = "needs LARP_PHONE_WAV, a recording of the phone's sounds"]
    fn print_the_notes_of_a_recording() {
        let Some(path) = std::env::var_os("LARP_PHONE_WAV") else {
            return;
        };
        let number = |name: &str, default: usize| {
            std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
        };
        let (from, pieces) = (number("LARP_PHONE_FROM", 0), number("LARP_PHONE_PIECES", 100));
        let bytes = std::fs::read(path).expect("the recording");
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0)
            .collect();
        let end = ((from + pieces + 1) * PIECE).min(samples.len());
        let mut voice = PhoneVoice::new(RATE);
        for (at, chunk) in samples[from * PIECE..end].chunks(PIECE).enumerate() {
            voice.push(chunk, 1.0);
            let tone = voice.ready.pop_back().flatten();
            if at > 0 {
                let piece = from + at - 1;
                println!("{piece:5}  note {:?}  tone {:?}", voice.note, tone.map(|t| (t.hz, t.gain_db)));
            }
        }
    }

    #[test]
    fn the_wav_header_says_one_channel_of_16_bits() {
        let header = wav_header(48_000, 3840);
        assert_eq!(&header[0..4], b"RIFF");
        assert_eq!(header[4..8], (36u32 + 3840).to_le_bytes());
        assert_eq!(&header[8..16], b"WAVEfmt ");
        assert_eq!(header[20..24], [1, 0, 1, 0], "PCM, one channel");
        assert_eq!(header[24..28], 48_000u32.to_le_bytes());
        assert_eq!(header[28..32], 96_000u32.to_le_bytes(), "bytes a second");
        assert_eq!(header[32..36], [2, 0, 16, 0], "2 bytes a sample, 16 bits");
        assert_eq!(&header[36..40], b"data");
        assert_eq!(header[40..44], 3840u32.to_le_bytes());
    }

    #[test]
    fn the_recorder_writes_the_sounding_pieces_and_their_tones() {
        let wav = std::env::temp_dir().join(format!("larp-phone-test-{}.wav", std::process::id()));
        let csv = wav.with_extension("csv");
        let mut voice = PhoneVoice::new(RATE);
        voice.record(Recorder::create(&wav, RATE).expect("a temporary file"));
        voice.push(&sines(&[(440.0, peak(-24.0))], 2 * PIECE), 1.0);
        voice.push(&sines(&[], PIECE), 1.0);
        voice.push(&sines(&[(880.0, peak(-90.0) * 0.5)], PIECE), 1.0);
        voice.push(&sines(&[(660.0, peak(-70.0))], PIECE), 1.0);
        voice.push(&sines(&[], PIECE), 1.0);
        let bytes = std::fs::read(&wav).expect("the WAV file");
        let lines = std::fs::read_to_string(&csv).expect("the CSV file");
        drop(voice);
        let _ = std::fs::remove_file(&wav);
        let _ = std::fs::remove_file(&csv);
        assert_eq!(bytes.len(), 44 + 3 * PIECE * 2, "three pieces: the silent ones are left out");
        assert_eq!(bytes[40..44], (3 * PIECE as u32 * 2).to_le_bytes(), "the size kept right");
        let lines: Vec<&str> = lines.lines().collect();
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[1].starts_with("0,") && lines[1].ends_with(",880,0"), "{}", lines[1]);
        assert!(lines[2].starts_with("1,") && lines[2].ends_with(",880,0"), "{}", lines[2]);
        let quiet = lines[3];
        assert!(quiet.starts_with("2,") && quiet.ends_with(",,"), "too quiet to play: {quiet}");
    }
}
