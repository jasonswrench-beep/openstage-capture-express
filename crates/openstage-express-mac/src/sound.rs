// SPDX-License-Identifier: Apache-2.0
//! Playing a cue sound on a Mac (spec section 4.2). The sounds themselves are made in `openstage_express_core::cues`, as WAV files;
//! this plays one with AppKit's `NSSound`, from memory, without waiting for it to end. It plays through the sound output the person
//! has chosen, at the volume the Mac gives the program.
//!
//! An `NSSound` must stay alive while it plays, so the four are made once per thread and kept.

use std::cell::RefCell;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::AllocAnyThread;
use objc2_app_kit::NSSound;
use objc2_foundation::NSData;
use openstage_express_core::cues::Cue;

/// The cue as a WAV file that stays in memory for as long as the program runs.
pub fn wav_of(cue: Cue) -> &'static [u8] {
    static WAVS: OnceLock<[Vec<u8>; 4]> = OnceLock::new();
    let all = WAVS.get_or_init(|| Cue::ALL.map(|c| c.wav()));
    let index = Cue::ALL.iter().position(|c| *c == cue).unwrap_or(0);
    &all[index]
}

thread_local! {
    static SOUNDS: RefCell<Vec<(Cue, Retained<NSSound>)>> = const { RefCell::new(Vec::new()) };
}

fn sound_of(cue: Cue) -> Option<Retained<NSSound>> {
    SOUNDS.with(|sounds| {
        let mut sounds = sounds.borrow_mut();
        if let Some((_, sound)) = sounds.iter().find(|(c, _)| *c == cue) {
            return Some(sound.clone());
        }
        let data = NSData::with_bytes(wav_of(cue));
        let sound = NSSound::initWithData(NSSound::alloc(), &data)?;
        sounds.push((cue, sound.clone()));
        Some(sound)
    })
}

/// Start playing `cue` and come back at once. A cue that is still playing is cut off by the next. Says whether the Mac took it.
pub fn play(cue: Cue) -> bool {
    SOUNDS.with(|sounds| {
        for (_, sound) in sounds.borrow().iter() {
            if sound.isPlaying() {
                sound.stop();
            }
        }
    });
    sound_of(cue).is_some_and(|sound| sound.play())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Nothing here plays a sound: the tests run on someone's computer, and a cue is heard.

    #[test]
    fn each_cue_is_kept_in_memory_as_the_wav_file_the_core_makes() {
        for cue in Cue::ALL {
            let kept = wav_of(cue);
            assert_eq!(kept, cue.wav().as_slice(), "{cue:?}");
            assert_eq!(wav_of(cue).as_ptr(), kept.as_ptr());
        }
        assert_ne!(wav_of(Cue::Start), wav_of(Cue::Step));
    }

    #[test]
    fn the_mac_reads_each_cue_as_a_sound() {
        for cue in Cue::ALL {
            let sound = sound_of(cue).unwrap_or_else(|| panic!("{cue:?} is a sound the Mac can play"));
            assert!(sound.duration() > 0.0, "{cue:?}");
        }
    }
}
