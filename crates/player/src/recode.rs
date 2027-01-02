//! Encoding a piece of a VP9 or AV1 film again, picture by picture. The transcoder of Windows cannot
//! begin in the middle of these: it gives up or shows what comes before. Reading them works, though, and
//! each picture comes with its time. So everything from the whole picture before the beginning is read,
//! and what is too early is thrown away.
use crate::cut::{Made, Progress, Stop};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::*;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

/// What is wanted. Times are moments of the source in seconds.
pub struct Order {
    pub from: f64,
    /// `None` for the end.
    pub to: Option<f64>,
    /// The new picture, as it is seen.
    pub w: u32,
    pub h: u32,
    /// How far it has to be turned for that, clockwise.
    pub turn: u32,
    pub fps: (u32, u32),
    /// Bits per second. Without sound the second is 0.
    pub video: u32,
    pub audio: u32,
    pub hertz: u32,
    /// Whether the graphics card may encode.
    pub card: bool,
}

/// Media Foundation counts in these.
const SECOND: i64 = 10_000_000;
/// Times in a file are rounded to milliseconds.
const NEAR: i64 = SECOND / 500;
const PICTURES: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
/// Two channels of 16 bits.
const BLOCK: usize = 4;
/// The encoder for AAC puts so much silence in front, and the file does not say so.
const DELAY: i64 = 1024;

/// Asked for only when needed: some editions of Windows come without these libraries, and with a fixed
/// link the whole program would not even start there.
macro_rules! asked_for {
    ($dll:literal, $name:ident($($a:ident: $t:ty),*)) => {
        #[allow(non_snake_case)]
        unsafe fn $name($($a: $t),*) -> Result<()> {
            let f = GetProcAddress(LoadLibraryExW(w!($dll), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?, PCSTR(concat!(stringify!($name), "\0").as_ptr()));
            let f: unsafe extern "system" fn($($t),*) -> HRESULT = std::mem::transmute(f.ok_or_else(Error::from_thread)?);
            f($($a),*).ok()
        }
    };
}
asked_for!("mfplat.dll", MFStartup(version: u32, flags: u32));
asked_for!("mfplat.dll", MFShutdown());
asked_for!("mfplat.dll", MFCreateAttributes(to: *mut Option<IMFAttributes>, size: u32));
asked_for!("mfplat.dll", MFCreateMediaType(to: *mut Option<IMFMediaType>));
asked_for!("mfplat.dll", MFCreateMemoryBuffer(size: u32, to: *mut Option<IMFMediaBuffer>));
asked_for!("mfplat.dll", MFCreateSample(to: *mut Option<IMFSample>));
asked_for!("mfreadwrite.dll", MFCreateSourceReaderFromURL(path: PCWSTR, how: *mut c_void, to: *mut Option<IMFSourceReader>));
asked_for!("mfreadwrite.dll", MFCreateSinkWriterFromURL(path: PCWSTR, stream: *mut c_void, how: *mut c_void, to: *mut Option<IMFSinkWriter>));
fn made<T>(make: impl FnOnce(*mut Option<T>) -> Result<()>) -> Result<T> {
    let mut t = None;
    make(&mut t)?;
    t.ok_or(Error::from(E_FAIL))
}
fn reader(path: &Path, how: &IMFAttributes) -> Result<IMFSourceReader> {
    made(|t| unsafe { MFCreateSourceReaderFromURL(PCWSTR(HSTRING::from(path.as_os_str()).as_ptr()), how.as_raw(), t) })
}

struct Started;
impl Started {
    fn new() -> Result<Started> {
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map(|_| Started)
    }
}
impl Drop for Started {
    fn drop(&mut self) {
        let _ = unsafe { MFShutdown() };
    }
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}
fn kind(major: &GUID, sub: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = made(|t| MFCreateMediaType(t))?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        Ok(t)
    }
}
fn switched_on(what: &GUID) -> Result<IMFAttributes> {
    unsafe {
        let a = made(|t| MFCreateAttributes(t, 1))?;
        a.SetUINT32(what, 1)?;
        Ok(a)
    }
}

/// A picture or a bit of sound, and its moment.
struct Bit {
    at: i64,
    long: i64,
    data: IMFSample,
}
/// Whether the film has more than 8 bits for each colour. The decoder for VP9 then hands out pictures
/// of another kind than it says, and they come out green.
fn deep_vp9(path: &Path) -> Result<bool> {
    unsafe {
        let reader = reader(path, &switched_on(&MF_SOURCE_READER_DISABLE_DXVA)?)?;
        if reader.GetNativeMediaType(PICTURES, 0)?.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_VP90 {
            return Ok(false);
        }
        let (mut flags, mut data) = (0, None);
        reader.ReadSample(PICTURES, 0, None, Some(&mut flags), None, Some(&mut data))?;
        // Two bits that are always the same, then the profile. 2 and 3 are the deep ones.
        bytes(&data.ok_or(Error::from(E_FAIL))?, |b| Ok(b.first().is_none_or(|b| b & 0x10 != 0)))
    }
}

struct Source {
    reader: IMFSourceReader,
    /// Points of the picture as it is read.
    size: (u32, u32),
    video: Option<Bit>,
    audio: Option<Bit>,
}
impl Source {
    /// Ready to read, with the first picture and the first sound. `w` and `h` is the size as it lies in the file.
    fn open(path: &Path, (w, h): (u32, u32), fps: (u32, u32), hertz: Option<u32>, from: Option<i64>) -> Result<Source> {
        unsafe {
            let reader = reader(path, &switched_on(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING)?)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(PICTURES, true)?;
            let t = kind(&MFMediaType_Video, &MFVideoFormat_NV12)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
            // For some files Windows believes in half of it, and would leave out every second picture.
            t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps.0, fps.1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            reader.SetCurrentMediaType(PICTURES, None, &t)?;
            steady(&reader)?;
            if let Some(hertz) = hertz {
                reader.SetStreamSelection(SOUND, true)?;
                reader.SetCurrentMediaType(SOUND, None, &sound(hertz)?)?;
            }
            if let Some(from) = from {
                reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(from))?;
            }
            let mut s = Source { reader, size: (w, h), video: None, audio: None };
            s.video = s.read(PICTURES)?;
            s.audio = hertz.map_or(Ok(None), |_| s.read(SOUND))?;
            Ok(s)
        }
    }
    /// The next one; `None` at the end.
    fn read(&self, stream: u32) -> Result<Option<Bit>> {
        loop {
            let (mut flags, mut at, mut data) = (0, 0, None);
            unsafe { self.reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut at), Some(&mut data)) }?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(E_FAIL.into());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 && stream == PICTURES {
                let now = unsafe { self.reader.GetCurrentMediaType(stream)?.GetUINT64(&MF_MT_FRAME_SIZE) }?;
                if now != pair(self.size.0, self.size.1) {
                    return Err(MF_E_INVALIDMEDIATYPE.into());
                }
            }
            if let Some(data) = data {
                // One that does not say when it belongs must not get in anywhere.
                let at = unsafe { data.GetSampleTime() }?;
                return Ok(Some(Bit { at, long: unsafe { data.GetSampleDuration() }.unwrap_or(0), data }));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
    }
    fn late(&self, from: i64) -> bool {
        [&self.video, &self.audio].into_iter().flatten().any(|b| b.at > from + NEAR)
    }
}

/// Pictures keep their own times. Otherwise what fills up the gaps in a film with an uneven rate shows
/// the next picture too early.
fn steady(reader: &IMFSourceReader) -> Result<()> {
    let all: IMFSourceReaderEx = reader.cast()?;
    for i in 0.. {
        let (mut sort, mut t) = (GUID::zeroed(), None);
        if unsafe { all.GetTransformForStream(PICTURES, i, Some(&mut sort), &mut t) }.is_err() {
            break;
        }
        if let Some(t) = t.filter(|_| sort == MFT_CATEGORY_VIDEO_PROCESSOR) {
            unsafe { t.GetAttributes()?.SetUINT32(&MF_XVP_DISABLE_FRC, 1) }?;
        }
    }
    Ok(())
}

fn sound(hertz: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = kind(&MFMediaType_Audio, &MFAudioFormat_PCM)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, hertz)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, BLOCK as u32)?;
        t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, hertz * BLOCK as u32)?;
        Ok(t)
    }
}

/// Lets `f` look at the bytes.
fn bytes<T>(s: &IMFSample, f: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
    unsafe {
        let b = s.ConvertToContiguousBuffer()?;
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        b.Lock(&mut p, None, Some(&mut n))?;
        let r = f(if p.is_null() { &[] } else { std::slice::from_raw_parts(p, n as usize) });
        b.Unlock()?;
        r
    }
}
fn sample(at: i64, long: i64, size: usize, fill: impl FnOnce(&mut [u8])) -> Result<IMFSample> {
    unsafe {
        let b = made(|t| MFCreateMemoryBuffer(size as u32, t))?;
        let mut p = std::ptr::null_mut();
        b.Lock(&mut p, None, None)?;
        // Nobody else has seen this memory yet.
        std::ptr::write_bytes(p, 0, size);
        fill(std::slice::from_raw_parts_mut(p, size));
        b.Unlock()?;
        b.SetCurrentLength(size as u32)?;
        let s = made(|t| MFCreateSample(t))?;
        s.AddBuffer(&b)?;
        s.SetSampleTime(at)?;
        s.SetSampleDuration(long)?;
        Ok(s)
    }
}

/// An NV12 picture of `w` by `h`, turned clockwise: the brightness, then half as many pairs of colour.
fn turned(w: usize, h: usize, from: &[u8], turn: u32, to: &mut [u8]) {
    let quarter = turn % 360 / 90;
    if quarter == 0 {
        return to.copy_from_slice(from);
    }
    let mut plane = |w: usize, h: usize, n: usize, start: usize| {
        let (nw, nh) = if quarter == 2 { (w, h) } else { (h, w) };
        for y in 0..nh {
            for x in 0..nw {
                let (sx, sy) = match quarter {
                    1 => (y, h - 1 - x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (w - 1 - y, x),
                };
                let (i, o) = (start + (sy * w + sx) * n, start + (y * nw + x) * n);
                to[o..o + n].copy_from_slice(&from[i..i + n]);
            }
        }
    };
    plane(w, h, 1, 0);
    plane(w / 2, h / 2, 2, w * h);
}

struct Target {
    writer: IMFSinkWriter,
    video: u32,
    audio: u32,
}
impl Target {
    fn new(path: &Path, o: &Order, seen: &IMFMediaType) -> Result<Target> {
        unsafe {
            let a = switched_on(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS)?;
            a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, o.card as u32)?;
            a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let writer = made(|t| MFCreateSinkWriterFromURL(PCWSTR(HSTRING::from(path.as_os_str()).as_ptr()), std::ptr::null_mut(), a.as_raw(), t))?;
            let film = |sub: &GUID| -> Result<IMFMediaType> {
                let t = kind(&MFMediaType_Video, sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, pair(o.w, o.h))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, pair(o.fps.0, o.fps.1))?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                // What the colours mean.
                for k in [MF_MT_YUV_MATRIX, MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_PRIMARIES, MF_MT_VIDEO_NOMINAL_RANGE] {
                    if let Ok(v) = seen.GetUINT32(&k) {
                        t.SetUINT32(&k, v)?;
                    }
                }
                Ok(t)
            };
            let t = film(&MFVideoFormat_H264)?;
            t.SetUINT32(&MF_MT_AVG_BITRATE, o.video)?;
            t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            let video = writer.AddStream(&t)?;
            writer.SetInputMediaType(video, &film(&MFVideoFormat_NV12)?, None)?;
            let mut audio = 0;
            if o.audio > 0 {
                let pcm = sound(o.hertz)?;
                let t = kind(&MFMediaType_Audio, &MFAudioFormat_AAC)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, o.hertz)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, o.audio / 8)?;
                audio = writer.AddStream(&t)?;
                writer.SetInputMediaType(audio, &pcm, None)?;
            }
            writer.BeginWriting()?;
            Ok(Target { writer, video, audio })
        }
    }
}

/// How many blocks of silence come before this bit of sound, and how many of its own are left out.
/// `done` is how many there are already, `at` where it belongs.
fn joined(done: i64, at: i64, hertz: u32) -> (i64, i64) {
    // Times are rounded. Only the beginning and real gaps count, otherwise it would crackle.
    match at - done {
        d if done > 0 && d.abs() < hertz as i64 / 25 => (0, 0),
        d => (d.max(0), (-d).max(0)),
    }
}

/// Writes the piece as an MP4 with H.264 and AAC.
pub fn write(source: &Path, out: &Path, o: &Order, stop: &AtomicBool, tell: &dyn Fn(Progress)) -> Made<()> {
    let _started = Started::new()?;
    if deep_vp9(source)? {
        return Err(Stop::Win(MF_E_INVALIDMEDIATYPE.into()));
    }
    let from = (o.from * SECOND as f64).round() as i64;
    let to = o.to.map_or(i64::MAX, |t| (t * SECOND as f64).round() as i64);
    let size = if matches!(o.turn % 360, 90 | 270) { (o.h, o.w) } else { (o.w, o.h) };
    let hertz = (o.audio > 0).then_some(o.hertz);
    let open = |hertz, from| Source::open(source, size, o.fps, hertz, from);
    let mut src = match open(hertz, Some(from)).or_else(|_| open(hertz, None)) {
        Err(_) if hertz.is_some() && open(None, None).is_ok() => return Err(Stop::Say("Windows kann den Ton dieses Videos nicht umwandeln.".into())),
        r => r?,
    };
    if src.late(from) {
        // Files without an index land anywhere. From the very beginning nothing is missed.
        drop(src);
        src = open(hertz, None)?;
    }
    let target = Target::new(out, o, &unsafe { src.reader.GetCurrentMediaType(PICTURES) }?)?;

    let mut held = src.video.take().ok_or(Stop::Win(E_FAIL.into()))?;
    let first = held.at;
    // The moment that becomes 0, known with the first picture that is kept.
    let mut zero = None;
    let (mut seen, mut heard, mut sounds) = (false, hertz.is_none(), 0i64);
    let mut last = -1.0;
    let hz = o.hertz as i64;
    let blocks = |t: i64| (t as i128 * hz as i128 / SECOND as i128) as i64;
    while !(seen && heard) {
        if stop.load(Ordering::Acquire) {
            return Err(Stop::Cancelled);
        }
        let ahead = zero.is_some_and(|z: i64| held.at - z > sounds * SECOND / hz);
        if !seen && (heard || !ahead) {
            let next = src.read(PICTURES)?;
            let next = next.filter(|n| n.at < to - NEAR);
            if let Some(n) = &next {
                if n.at <= held.at {
                    return Err(Stop::Win(MF_E_INVALID_TIMESTAMP.into()));
                }
                if n.at <= from + NEAR {
                    held = next.unwrap();
                    continue;
                }
            }
            // The picture that is on the screen at the beginning comes first. It may have been there for long.
            let near = SECOND * 3 * o.fps.1 as i64 / (2 * o.fps.0 as i64);
            let z = *zero.get_or_insert(if (0..near).contains(&(from - held.at)) { held.at } else { from });
            let at = (held.at - z).max(0);
            let until = next.as_ref().map_or((held.at + held.long).min(to), |n| n.at) - z;
            let all = size.0 as usize * size.1 as usize * 3 / 2;
            let s = bytes(&held.data, |b| {
                let b = b.get(..all).ok_or(Error::from(E_FAIL))?;
                sample(at, (until - at).max(1), all, |t| turned(size.0 as usize, size.1 as usize, b, o.turn, t))
            })?;
            unsafe { target.writer.WriteSample(target.video, &s) }?;
            match next {
                Some(n) => held = n,
                None => {
                    seen = true;
                    unsafe { target.writer.NotifyEndOfSegment(target.video) }?;
                }
            }
        } else {
            let bit = match src.audio.take() {
                Some(b) => Some(b),
                None => src.read(SOUND)?,
            };
            let z = zero.unwrap_or(from);
            let most = if to == i64::MAX { i64::MAX } else { (blocks(to - z) - DELAY).max(0) };
            match bit {
                Some(b) if sounds < most => {
                    let (silent, early) = joined(sounds, blocks(b.at - z) - DELAY, o.hertz);
                    let mut left = silent.min(most - sounds);
                    while left > 0 {
                        let n = left.min(hz);
                        let s = sample(sounds * SECOND / hz, n * SECOND / hz, n as usize * BLOCK, |_| {})?;
                        unsafe { target.writer.WriteSample(target.audio, &s) }?;
                        (sounds, left) = (sounds + n, left - n);
                    }
                    let s = bytes(&b.data, |b| {
                        let b = b.get(early as usize * BLOCK..).unwrap_or(&[]);
                        let n = (b.len() / BLOCK).min((most - sounds).max(0) as usize);
                        (n > 0).then(|| sample(sounds * SECOND / hz, n as i64 * SECOND / hz, n * BLOCK, |t| t.copy_from_slice(&b[..n * BLOCK])).map(|s| (s, n))).transpose()
                    })?;
                    if let Some((s, n)) = s {
                        unsafe { target.writer.WriteSample(target.audio, &s) }?;
                        sounds += n as i64;
                    }
                }
                _ => {
                    heard = true;
                    unsafe { target.writer.NotifyEndOfSegment(target.audio) }?;
                }
            }
        }
        if to != i64::MAX {
            let v = (held.at - first) as f32 / (to - first).max(1) as f32;
            if v - last >= 0.002 {
                last = v;
                tell(Progress::At(v.clamp(0.0, 1.0)));
            }
        }
    }
    unsafe { target.writer.Finalize() }?;
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Time and brightness of every picture, and when it stops being silent, all in seconds.
    #[allow(clippy::type_complexity)]
    pub fn watch(path: &Path, fps: u32) -> Result<(Vec<(f64, f64)>, Option<f64>)> {
        let _started = Started::new()?;
        let (w, h, hertz) = (256, 144, 48_000);
        let mut src = Source::open(path, (w, h), (fps, 1), Some(hertz), None)?;
        let (mut pictures, mut tone) = (vec![], None);
        let mut next = src.video.take();
        while let Some(b) = next {
            let all = (w * h) as usize;
            let sum = bytes(&b.data, |b| Ok(b[..all].iter().map(|v| *v as u64).sum::<u64>()))?;
            pictures.push((b.at as f64 / SECOND as f64, sum as f64 / all as f64));
            next = src.read(PICTURES)?;
        }
        let mut next = src.audio.take();
        while let (Some(b), None) = (next, tone) {
            let loud = bytes(&b.data, |b| Ok(b.as_chunks::<BLOCK>().0.iter().position(|s| i16::from_le_bytes([s[0], s[1]]).abs() > 3000)))?;
            tone = loud.map(|n| b.at as f64 / SECOND as f64 + n as f64 / hertz as f64);
            next = src.read(SOUND)?;
        }
        Ok((pictures, tone))
    }
    #[test]
    fn sound_is_joined() {
        // The beginning is exact, small steps do not count, gaps do.
        assert_eq!((joined(0, 5, 48_000), joined(0, -700, 48_000)), ((5, 0), (0, 700)));
        assert_eq!((joined(9000, 9100, 48_000), joined(9000, 8900, 48_000)), ((0, 0), (0, 0)));
        assert_eq!((joined(9000, 19_000, 48_000), joined(9000, 4000, 48_000)), ((10_000, 0), (0, 5000)));
    }
    #[test]
    fn colours_turn_with_the_picture() {
        // 4 by 2 points, and two pairs of colour.
        let p = [1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 21, 22];
        let go = |turn| {
            let mut to = [0; 12];
            turned(4, 2, &p, turn, &mut to);
            to
        };
        assert_eq!(go(0), p);
        assert_eq!(go(90), [5, 1, 6, 2, 7, 3, 8, 4, 11, 12, 21, 22]);
        assert_eq!(go(180), [8, 7, 6, 5, 4, 3, 2, 1, 21, 22, 11, 12]);
        assert_eq!(go(270), [4, 8, 3, 7, 2, 6, 1, 5, 21, 22, 11, 12]);
    }
}
