//! The real model servers on a real Pidgin clip. Runs only with
//! `--features real-models`, and needs these set to files:
//! `TAKKIE_WHISPER_SERVER`, `TAKKIE_WHISPER_MODEL`, `TAKKIE_LLAMA_SERVER`,
//! `TAKKIE_LLAMA_MODEL` and `TAKKIE_PIDGIN_CLIP` (a 16-bit WAV).
#![cfg(feature = "real-models")]

use std::env;
use std::path::PathBuf;
use std::time::Instant;

use takkie_engine::audio::lab::{Clip, frames};
use takkie_speech::{LlamaServer, Transcriber, Translator, WhisperServer};

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn file(name: &str) -> Outcome<PathBuf> {
    let path = PathBuf::from(env::var_os(name).ok_or(format!("set {name}"))?);
    if !path.is_file() {
        return Err(format!("{name}: no file at {}", path.display()).into());
    }
    Ok(path)
}

fn clip_at_48_khz() -> Outcome<Vec<f32>> {
    let bytes = std::fs::read(file("TAKKIE_PIDGIN_CLIP")?)?;
    let field = |at: usize, len: usize| bytes.get(at..at + len).ok_or("not a WAV file");
    let rate = u32::from_le_bytes(field(24, 4)?.try_into()?);
    let channels = usize::from(u16::from_le_bytes(field(22, 2)?.try_into()?));
    let data = bytes
        .windows(4)
        .position(|w| w == b"data")
        .ok_or("no data chunk")?
        + 8;
    let samples: Vec<f32> = bytes
        .get(data..)
        .ok_or("no samples")?
        .chunks_exact(2 * channels)
        .map(|frame| f32::from(i16::from_le_bytes([frame[0], frame[1]])) / 32_768.0)
        .collect();
    Ok(frames(&mut Clip::new(rate, samples))?)
}

#[test]
fn a_pidgin_clip_becomes_english_on_this_machine() {
    let audio = clip_at_48_khz().unwrap();
    let mut whisper = WhisperServer::start(
        &file("TAKKIE_WHISPER_SERVER").unwrap(),
        &file("TAKKIE_WHISPER_MODEL").unwrap(),
        "yo",
        4,
        18_091,
    )
    .unwrap();
    let mut llama = LlamaServer::start(
        &file("TAKKIE_LLAMA_SERVER").unwrap(),
        &file("TAKKIE_LLAMA_MODEL").unwrap(),
        4,
        18_092,
    )
    .unwrap();
    let ended = Instant::now();
    let said = whisper.transcribe(&audio).unwrap();
    let heard = ended.elapsed();
    let english = llama.translate(&said).unwrap();
    let took = ended.elapsed();
    assert!(said.split_whitespace().count() >= 3, "{said}");
    assert!(!english.is_empty());
    eprintln!(
        "{:.1} s of Pidgin: text after {:.1} s, English after {:.1} s\n  {said}\n  {english}",
        audio.len() as f32 / 48_000.0,
        heard.as_secs_f32(),
        took.as_secs_f32()
    );
}
