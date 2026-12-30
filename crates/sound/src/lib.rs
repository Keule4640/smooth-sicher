//! The equalizer inside the player of Windows. `MediaPlayer` takes effects only as a class with a name,
//! which it creates itself; the manifest of the player says that the class is in this library.
//! The library is loaded into the player, so what the player sets here is heard at once.
#![cfg(windows)]
use smooth_core::player_sound::{Equalizer, Sound, NUMBERS};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::Mutex;
use windows::core::*;
use windows::Foundation::Collections::IPropertySet;
use windows::Media::Effects::*;
use windows::Media::MediaProperties::*;
use windows::Media::{AudioBufferAccessMode, IMediaExtension, IMediaExtension_Impl};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_POINTER, S_FALSE};
use windows::Win32::System::WinRT::{IActivationFactory, IActivationFactory_Impl, IMemoryBufferByteAccess};
use windows_collections::IVectorView;

const CLASS: &str = "SmoothPlayer.Klang";

static NOW: [AtomicU32; NUMBERS] = [const { AtomicU32::new(0) }; NUMBERS];
/// Goes up with each change.
static TURN: AtomicU32 = AtomicU32::new(1);
/// Pieces of sound that came by.
static HEARD: AtomicU32 = AtomicU32::new(0);

/// `numbers` are the twelve of `Sound::numbers`.
/// # Safety
/// They have to be there.
#[no_mangle]
pub unsafe extern "system" fn SmoothKlangSet(numbers: *const f32) {
    if numbers.is_null() {
        return;
    }
    for (i, n) in NOW.iter().enumerate() {
        n.store(numbers.add(i).read_unaligned().to_bits(), Relaxed);
    }
    TURN.fetch_add(1, Release);
}
/// Counts up as long as sound runs through here.
#[no_mangle]
pub extern "system" fn SmoothKlangHeard() -> u32 {
    HEARD.load(Relaxed)
}

#[derive(Default)]
struct Inside {
    work: Option<Equalizer>,
    /// Which change it knows.
    turn: u32,
}
// Windows asks for the second one too, and it is only there when it is named.
#[implement(IBasicAudioEffect, IMediaExtension)]
struct Klang(Mutex<Inside>);
impl Klang_Impl {
    fn inside(&self) -> std::sync::MutexGuard<'_, Inside> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
impl IMediaExtension_Impl for Klang_Impl {
    fn SetProperties(&self, _: Ref<IPropertySet>) -> Result<()> {
        Ok(())
    }
}
impl IBasicAudioEffect_Impl for Klang_Impl {
    fn UseInputFrameForOutput(&self) -> Result<bool> {
        Ok(true)
    }
    fn SupportedEncodingProperties(&self) -> Result<IVectorView<AudioEncodingProperties>> {
        // Windows converts to one of these.
        let mut v = vec![];
        for channels in [2, 1] {
            for rate in [48_000, 44_100, 96_000, 88_200, 192_000, 176_400, 32_000] {
                let p = AudioEncodingProperties::CreatePcm(rate, channels, 32)?;
                p.SetSubtype(&MediaEncodingSubtypes::Float()?)?;
                v.push(Some(p));
            }
        }
        Ok(v.into())
    }
    fn SetEncodingProperties(&self, p: Ref<AudioEncodingProperties>) -> Result<()> {
        let p = p.ok()?;
        let float = p.BitsPerSample()? == 32;
        let mut i = self.inside();
        // Anything else goes through as it is.
        i.work = if float { Some(Equalizer::new(p.SampleRate()?, p.ChannelCount()?)) } else { None };
        i.turn = 0;
        Ok(())
    }
    fn ProcessFrame(&self, c: Ref<ProcessAudioFrameContext>) -> Result<()> {
        let mut i = self.inside();
        let Inside { work: Some(e), turn } = &mut *i else { return Ok(()) };
        let now = TURN.load(Acquire);
        if now != *turn {
            let v = std::array::from_fn(|i| f32::from_bits(NOW[i].load(Relaxed)));
            e.configure(&Sound::from_numbers(&v));
            if *turn == 0 {
                e.reset();
            }
            *turn = now;
        }
        // Should Windows not hand out the sound this once, it stays as it is. Silence would be worse.
        if e.idle() || c.ok().and_then(|c| edit(c, e)).is_ok() {
            HEARD.fetch_add(1, Relaxed);
        }
        Ok(())
    }
    fn Close(&self, _: MediaEffectClosedReason) -> Result<()> {
        Ok(())
    }
    fn DiscardQueuedFrames(&self) -> Result<()> {
        if let Some(e) = &mut self.inside().work {
            e.reset();
        }
        Ok(())
    }
}
fn edit(c: &ProcessAudioFrameContext, e: &mut Equalizer) -> Result<()> {
    let buffer = c.InputFrame()?.LockBuffer(AudioBufferAccessMode::ReadWrite)?;
    let done = (|| {
        let place = buffer.CreateReference()?;
        let bytes: IMemoryBufferByteAccess = place.cast()?;
        let (mut data, mut room) = (std::ptr::null_mut(), 0);
        unsafe { bytes.GetBuffer(&mut data, &mut room)? };
        let n = buffer.Length()?.min(room) as usize / size_of::<f32>();
        let data = data as *mut f32;
        if !data.is_null() && data.is_aligned() {
            // It is ours until `place` is closed.
            e.process(unsafe { std::slice::from_raw_parts_mut(data, n) });
        }
        drop(bytes);
        place.Close()
    })();
    let _ = buffer.Close();
    done
}

#[implement(IActivationFactory)]
struct Factory;
impl IActivationFactory_Impl for Factory_Impl {
    fn ActivateInstance(&self) -> Result<IInspectable> {
        let k: IBasicAudioEffect = Klang(Mutex::default()).into();
        k.cast()
    }
}
/// Windows asks for the class here.
/// # Safety
/// Called by Windows as documented.
#[no_mangle]
pub unsafe extern "system" fn DllGetActivationFactory(name: Ref<HSTRING>, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    out.write(std::ptr::null_mut());
    if *name != *CLASS {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let f: IActivationFactory = Factory.into();
    out.write(f.into_raw());
    HRESULT(0)
}
/// It stays for as long as the player runs.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
