//! Captions: each press someone finishes, turned into text and then into
//! English, on a thread of its own.

use std::io;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, select};
use takkie_core::PeerId;
use takkie_engine::Transmission;
use thiserror::Error;

mod servers;

pub use servers::{LlamaServer, WhisperServer};

/// Turns speech into text in the language it was spoken.
pub trait Transcriber: Send {
    /// The words in `audio`, mono at 48 kHz. Empty when nothing was said.
    ///
    /// # Errors
    /// [`SpeechError::Transcribe`] when the model fails.
    fn transcribe(&mut self, audio: &[f32]) -> Result<String, SpeechError>;
}

/// Turns text into English.
pub trait Translator: Send {
    /// `text` in English.
    ///
    /// # Errors
    /// [`SpeechError::Translate`] when the model fails.
    fn translate(&mut self, text: &str) -> Result<String, SpeechError>;
}

/// Why a press got no caption.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SpeechError {
    /// Speech to text failed.
    #[error("speech to text failed: {0}")]
    Transcribe(String),
    /// Translation failed.
    #[error("translation failed: {0}")]
    Translate(String),
    /// A model server couldn't start.
    #[error("model server unavailable: {0}")]
    Unavailable(String),
}

/// What one press said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caption {
    /// Who spoke.
    pub sender: PeerId,
    /// The words as they were spoken.
    pub said: String,
    /// The same in English.
    pub english: String,
    /// How long they spoke.
    pub spoke_for: Duration,
    /// From the end of the press to the caption.
    pub took: Duration,
}

/// What the caption worker sends back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptionEvent {
    /// A press was turned into a caption.
    Caption(Caption),
    /// A press could not be.
    Failed {
        /// Who spoke.
        sender: PeerId,
        /// Why.
        error: SpeechError,
    },
}

/// The thread that captions presses, one at a time. Dropping it stops it.
pub struct CaptionWorker {
    stop: Option<Sender<()>>,
    handle: Option<JoinHandle<()>>,
}

impl CaptionWorker {
    /// Captions every press from `presses` and sends the results to
    /// `captions`, until `presses` closes or the worker is dropped.
    ///
    /// # Errors
    /// The OS error when the thread can't start.
    pub fn spawn(
        presses: Receiver<Transmission>,
        mut transcriber: Box<dyn Transcriber>,
        mut translator: Box<dyn Translator>,
        captions: Sender<CaptionEvent>,
    ) -> io::Result<Self> {
        let (stop, stopped) = bounded::<()>(0);
        let handle = thread::Builder::new()
            .name("takkie-captions".into())
            .spawn(move || {
                loop {
                    select! {
                        recv(presses) -> press => {
                            let Ok(press) = press else { break };
                            let event = caption(&press, transcriber.as_mut(), translator.as_mut());
                            if let Some(event) = event
                                && captions.send(event).is_err()
                            {
                                break;
                            }
                        }
                        recv(stopped) -> _ => break,
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop),
            handle: Some(handle),
        })
    }
}

impl Drop for CaptionWorker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            tracing::warn!("the caption thread panicked");
        }
    }
}

fn caption(
    press: &Transmission,
    transcriber: &mut dyn Transcriber,
    translator: &mut dyn Translator,
) -> Option<CaptionEvent> {
    let failed = |error| {
        tracing::info!(sender = %press.sender, "no caption: {error}");
        Some(CaptionEvent::Failed {
            sender: press.sender,
            error,
        })
    };
    let said = match transcriber.transcribe(&press.audio) {
        Ok(said) => said.trim().to_owned(),
        Err(error) => return failed(error),
    };
    if said.is_empty() {
        return None;
    }
    let english = match translator.translate(&said) {
        Ok(english) => english.trim().to_owned(),
        Err(error) => return failed(error),
    };
    Some(CaptionEvent::Caption(Caption {
        sender: press.sender,
        said,
        english,
        spoke_for: press.ended.saturating_duration_since(press.started),
        took: Instant::now().saturating_duration_since(press.ended),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::unbounded;

    struct Counting;

    impl Transcriber for Counting {
        fn transcribe(&mut self, audio: &[f32]) -> Result<String, SpeechError> {
            match audio.len() {
                0 => Ok(String::new()),
                1 => Err(SpeechError::Transcribe("bad audio".into())),
                n => Ok(format!("{n} samples dey")),
            }
        }
    }

    struct Shouting;

    impl Translator for Shouting {
        fn translate(&mut self, text: &str) -> Result<String, SpeechError> {
            Ok(text.to_uppercase())
        }
    }

    fn press(sender: u64, samples: usize) -> Transmission {
        let ended = Instant::now();
        Transmission {
            sender: PeerId::new(sender),
            started: ended - Duration::from_millis(500),
            ended,
            audio: vec![0.1; samples],
        }
    }

    fn worker() -> (Sender<Transmission>, Receiver<CaptionEvent>, CaptionWorker) {
        let (presses_in, presses) = unbounded();
        let (captions_in, captions) = unbounded();
        let worker =
            CaptionWorker::spawn(presses, Box::new(Counting), Box::new(Shouting), captions_in)
                .unwrap();
        (presses_in, captions, worker)
    }

    fn next(captions: &Receiver<CaptionEvent>) -> CaptionEvent {
        captions.recv_timeout(Duration::from_secs(2)).unwrap()
    }

    #[test]
    fn a_press_becomes_a_caption_with_both_texts() {
        let (presses, captions, _worker) = worker();
        presses.send(press(7, 960)).unwrap();
        let CaptionEvent::Caption(caption) = next(&captions) else {
            unreachable!("waited for a caption");
        };
        assert_eq!(caption.sender, PeerId::new(7));
        assert_eq!(caption.said, "960 samples dey");
        assert_eq!(caption.english, "960 SAMPLES DEY");
        assert_eq!(caption.spoke_for, Duration::from_millis(500));
    }

    #[test]
    fn captions_keep_the_order_of_the_presses() {
        let (presses, captions, _worker) = worker();
        for samples in [10, 20, 30] {
            presses.send(press(1, samples)).unwrap();
        }
        let said: Vec<String> = (0..3)
            .map(|_| match next(&captions) {
                CaptionEvent::Caption(caption) => caption.said,
                other => unreachable!("{other:?}"),
            })
            .collect();
        assert_eq!(said, ["10 samples dey", "20 samples dey", "30 samples dey"]);
    }

    #[test]
    fn a_failure_is_reported_and_the_next_press_still_captioned() {
        let (presses, captions, _worker) = worker();
        presses.send(press(3, 1)).unwrap();
        presses.send(press(4, 5)).unwrap();
        assert_eq!(
            next(&captions),
            CaptionEvent::Failed {
                sender: PeerId::new(3),
                error: SpeechError::Transcribe("bad audio".into()),
            }
        );
        assert!(matches!(next(&captions), CaptionEvent::Caption(c) if c.sender == PeerId::new(4)));
    }

    #[test]
    fn silence_gets_no_caption() {
        let (presses, captions, _worker) = worker();
        presses.send(press(1, 0)).unwrap();
        presses.send(press(1, 4)).unwrap();
        assert!(matches!(next(&captions), CaptionEvent::Caption(c) if c.said == "4 samples dey"));
    }

    #[test]
    fn dropping_the_worker_stops_it_while_presses_stay_open() {
        let (presses, captions, worker) = worker();
        let started = Instant::now();
        drop(worker);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(presses.send(press(1, 4)).is_err());
        assert!(captions.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
