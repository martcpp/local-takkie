//! Captions: starts the model servers on a thread of its own, so the screen
//! comes up at once, then hands finished presses to the caption worker.

use std::path::{Path, PathBuf};
use std::thread;

use crossbeam_channel::{Receiver, bounded, unbounded};
use takkie_engine::Transmission;
use takkie_speech::{CaptionEvent, CaptionWorker, LlamaServer, SpeechError, WhisperServer};

const THREADS: usize = 4;
// The Pidgin fine-tune answers to Whisper's Yoruba token (ADR 0017).
const PIDGIN_AS_WHISPER_HEARS_IT: &str = "yo";

/// `models` in the app's data folder.
pub(crate) fn default_models() -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "takkie")?;
    Some(dirs.data_dir().join("models"))
}

/// Whether the servers came up.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Started {
    On,
    Off(String),
}

/// Captions on their way. Dropping it stops the servers.
pub(crate) struct Captions {
    events: Receiver<CaptionEvent>,
    notes: Receiver<Started>,
    ready: Receiver<CaptionWorker>,
    worker: Option<CaptionWorker>,
}

impl Captions {
    /// Starts the servers, then captions each press; `notes` says if they fail.
    pub(crate) fn start(models: PathBuf, presses: Receiver<Transmission>) -> Self {
        let (events_in, events) = unbounded();
        let (notes_in, notes) = unbounded();
        let (ready_in, ready) = bounded(1);
        let starting = notes_in.clone();
        let started = thread::Builder::new()
            .name("takkie-caption-start".into())
            .spawn(move || {
                let worker = servers(&models).and_then(|(whisper, llama)| {
                    CaptionWorker::spawn(presses, Box::new(whisper), Box::new(llama), events_in)
                        .map_err(|error| SpeechError::Unavailable(error.to_string()))
                });
                let note = match worker {
                    Ok(worker) => {
                        tracing::info!("captions on");
                        let _ = ready_in.send(worker);
                        Started::On
                    }
                    Err(error) => {
                        tracing::info!("captions off: {error}");
                        Started::Off(error.to_string())
                    }
                };
                let _ = starting.send(note);
            });
        if let Err(error) = started {
            tracing::info!("captions off: {error}");
            let _ = notes_in.send(Started::Off(error.to_string()));
        }
        Self {
            events,
            notes,
            ready,
            worker: None,
        }
    }

    /// Captions made since the last call.
    pub(crate) fn take(&mut self) -> Vec<CaptionEvent> {
        if self.worker.is_none() {
            self.worker = self.ready.try_recv().ok();
        }
        self.events.try_iter().collect()
    }

    /// Whether the servers came up, once they have tried.
    pub(crate) fn notes(&self) -> Vec<Started> {
        self.notes.try_iter().collect()
    }
}

fn servers(models: &Path) -> Result<(WhisperServer, LlamaServer), SpeechError> {
    let program = |dir: &str, name: &str| {
        models
            .join(dir)
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    };
    let whisper_server = program("whisper", "whisper-server");
    let whisper_model = models.join("whisper").join("model.bin");
    let llama_server = program("llama", "llama-server");
    let llama_model = models.join("llama").join("model.gguf");
    if let Some(missing) = [&whisper_server, &whisper_model, &llama_server, &llama_model]
        .into_iter()
        .find(|file| !file.is_file())
    {
        return Err(SpeechError::Unavailable(format!(
            "{} is missing, docs/translation.md says how to set up the models",
            missing.display()
        )));
    }
    let whisper = WhisperServer::start(
        &whisper_server,
        &whisper_model,
        PIDGIN_AS_WHISPER_HEARS_IT,
        THREADS,
    )?;
    let llama = LlamaServer::start(&llama_server, &llama_model, THREADS)?;
    Ok((whisper, llama))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn missing_models_turn_captions_off_and_say_so() {
        let (_presses_in, presses) = bounded(1);
        let captions = Captions::start(PathBuf::from("no-such-models"), presses);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut notes = Vec::new();
        while notes.is_empty() && Instant::now() < deadline {
            notes = captions.notes();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            matches!(notes.as_slice(), [Started::Off(why)] if why.contains("docs/translation.md")),
            "{notes:?}"
        );
    }
}
