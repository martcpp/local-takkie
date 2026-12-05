//! Speech to text and translation through model servers this app runs on
//! the same machine: whisper.cpp's `whisper-server` and llama.cpp's
//! `llama-server`. Nothing leaves the machine.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use takkie_engine::audio::resample::{FRAME, Resampler};

use crate::{SpeechError, Transcriber, Translator};

const WHISPER_RATE: u32 = 16_000;
const READY_WITHIN: Duration = Duration::from_secs(120);
const ANSWER_WITHIN: Duration = Duration::from_secs(120);

const SYSTEM: &str = "You translate Nigerian Pidgin into plain, natural English. \
                      Reply with the English translation only: no notes, no explanation, no thinking aloud.";
const EXAMPLES: [(&str, &str); 4] = [
    ("Wetin you dey do for there?", "What are you doing there?"),
    (
        "I no fit come today, my pikin dey sick.",
        "I can't come today, my child is sick.",
    ),
    (
        "Make una carry di chair go back.",
        "Carry the chairs to the back.",
    ),
    (
        "Dem don finish di work since yesterday.",
        "They finished the work yesterday.",
    ),
];

/// A server this app started. Dropping it stops the server.
struct LocalServer {
    child: Child,
    base: String,
    agent: ureq::Agent,
}

impl LocalServer {
    fn start(program: &Path, args: &[String]) -> Result<Self, SpeechError> {
        let unavailable =
            |why: String| SpeechError::Unavailable(format!("{}: {why}", program.display()));
        let port = free_port().map_err(|error| unavailable(error.to_string()))?;
        let child = Command::new(program)
            .args(args)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| unavailable(error.to_string()))?;
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(ANSWER_WITHIN))
            .http_status_as_error(false)
            .build()
            .into();
        let mut server = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            agent,
        };
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let deadline = Instant::now() + READY_WITHIN;
        loop {
            if let Ok(Some(status)) = server.child.try_wait() {
                return Err(unavailable(format!("stopped while starting ({status})")));
            }
            if TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok()
                && server.ready()
            {
                return Ok(server);
            }
            if Instant::now() >= deadline {
                return Err(unavailable(format!("not ready after {READY_WITHIN:?}")));
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    // llama-server answers 503 while it loads; whisper-server has no health
    // page and only listens once its model is loaded.
    fn ready(&self) -> bool {
        self.agent
            .get(format!("{}/health", self.base))
            .call()
            .is_ok_and(|reply| reply.status() != 503)
    }
}

// A fixed port may belong to another program, which would hear every press.
fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

/// Model text without control characters, so it can't drive the terminal.
fn printable(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        if self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
    }
}

/// Speech to text with whisper.cpp's `whisper-server` and a Whisper model in
/// its format.
pub struct WhisperServer {
    server: LocalServer,
    language: String,
}

impl WhisperServer {
    /// Starts `program` with `model`, listening for `language`, a Whisper
    /// language code such as `"yo"`.
    ///
    /// # Errors
    /// [`SpeechError::Unavailable`] when the server won't start.
    pub fn start(
        program: &Path,
        model: &Path,
        language: &str,
        threads: usize,
    ) -> Result<Self, SpeechError> {
        let args = [
            "-m".into(),
            model.display().to_string(),
            "-l".into(),
            language.into(),
            "-t".into(),
            threads.to_string(),
            "-nt".into(),
        ];
        Ok(Self {
            server: LocalServer::start(program, &args)?,
            language: language.into(),
        })
    }
}

impl Transcriber for WhisperServer {
    fn transcribe(&mut self, audio: &[f32]) -> Result<String, SpeechError> {
        let failed = |why: String| SpeechError::Transcribe(why);
        let wav = wav16(&to_whisper_rate(audio).map_err(|error| failed(error.to_string()))?);
        let boundary = "takkie-speech-boundary";
        let fields = [
            ("temperature", "0"),
            ("response_format", "json"),
            ("language", self.language.as_str()),
        ];
        let body = multipart(boundary, &wav, &fields);
        let mut reply = self
            .server
            .agent
            .post(format!("{}/inference", self.server.base))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .send(&body[..])
            .map_err(|error| failed(error.to_string()))?;
        if reply.status() != 200 {
            return Err(failed(format!(
                "whisper-server answered {}",
                reply.status()
            )));
        }
        let answer: Value = reply
            .body_mut()
            .read_json()
            .map_err(|error| failed(error.to_string()))?;
        answer["text"]
            .as_str()
            .map(printable)
            .ok_or_else(|| failed("no text in the answer".into()))
    }
}

/// Translation into English with llama.cpp's `llama-server` and a model in
/// GGUF form.
pub struct LlamaServer {
    server: LocalServer,
}

impl LlamaServer {
    /// Starts `program` with `model`.
    ///
    /// # Errors
    /// [`SpeechError::Unavailable`] when the server won't start.
    pub fn start(program: &Path, model: &Path, threads: usize) -> Result<Self, SpeechError> {
        let args = [
            "-m".into(),
            model.display().to_string(),
            "-t".into(),
            threads.to_string(),
            "-c".into(),
            "2048".into(),
            "--reasoning-budget".into(),
            "0".into(),
            "--no-webui".into(),
        ];
        Ok(Self {
            server: LocalServer::start(program, &args)?,
        })
    }
}

impl Translator for LlamaServer {
    fn translate(&mut self, text: &str) -> Result<String, SpeechError> {
        let failed = |why: String| SpeechError::Translate(why);
        let mut reply = self
            .server
            .agent
            .post(format!("{}/v1/chat/completions", self.server.base))
            .send_json(request(text))
            .map_err(|error| failed(error.to_string()))?;
        if reply.status() != 200 {
            return Err(failed(format!("llama-server answered {}", reply.status())));
        }
        let answer: Value = reply
            .body_mut()
            .read_json()
            .map_err(|error| failed(error.to_string()))?;
        answer["choices"][0]["message"]["content"]
            .as_str()
            .map(printable)
            .ok_or_else(|| failed("no translation in the answer".into()))
    }
}

fn request(text: &str) -> Value {
    let mut messages = vec![json!({"role": "system", "content": SYSTEM})];
    for (pidgin, english) in EXAMPLES {
        messages.push(json!({"role": "user", "content": pidgin}));
        messages.push(json!({"role": "assistant", "content": english}));
    }
    messages.push(json!({"role": "user", "content": text}));
    json!({
        "messages": messages,
        "temperature": 0,
        "max_tokens": 200,
        "chat_template_kwargs": {"enable_thinking": false},
    })
}

fn to_whisper_rate(
    audio: &[f32],
) -> Result<Vec<f32>, takkie_engine::audio::resample::ResampleError> {
    let mut resampler = Resampler::playback(WHISPER_RATE)?;
    let mut output = vec![0.0; resampler.output_max()];
    let mut resampled = Vec::with_capacity(audio.len() / 3 + FRAME);
    for chunk in audio.chunks(FRAME) {
        let mut frame = [0.0; FRAME];
        frame[..chunk.len()].copy_from_slice(chunk);
        let written = resampler.process(&frame, &mut output)?;
        resampled.extend_from_slice(&output[..written]);
    }
    Ok(resampled)
}

fn wav16(samples: &[f32]) -> Vec<u8> {
    let data_len = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&data_len.saturating_add(36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&WHISPER_RATE.to_le_bytes());
    wav.extend_from_slice(&(WHISPER_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        wav.extend_from_slice(&value.to_le_bytes());
    }
    wav
}

fn multipart(boundary: &str, wav: &[u8], fields: &[(&str, &str)]) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 512);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"press.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_at_48_khz_becomes_a_second_at_16_khz() {
        let resampled = to_whisper_rate(&vec![0.25; 48_000]).unwrap();
        assert!(
            (15_900..=16_100).contains(&resampled.len()),
            "{}",
            resampled.len()
        );
    }

    #[test]
    fn a_part_frame_is_padded_not_lost() {
        let resampled = to_whisper_rate(&vec![0.25; 1_000]).unwrap();
        assert!(resampled.len() >= 320, "{}", resampled.len());
    }

    #[test]
    fn the_wav_header_says_16_bit_mono_at_16_khz() {
        let wav = wav16(&[0.0, 1.0, -1.0]);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes([wav[46], wav[47]]), i16::MAX);
        assert_eq!(wav.len(), 44 + 6);
    }

    #[test]
    fn the_form_carries_each_field_and_the_file() {
        let body =
            String::from_utf8_lossy(&multipart("b", b"WAVE", &[("language", "yo")])).into_owned();
        assert!(body.starts_with("--b\r\n"));
        assert!(body.contains("name=\"language\"\r\n\r\nyo\r\n"));
        assert!(body.contains("name=\"file\"; filename=\"press.wav\""));
        assert!(body.ends_with("WAVE\r\n--b--\r\n"));
    }

    #[test]
    fn model_text_cannot_drive_the_terminal() {
        assert_eq!(
            printable("  What \u{1b}[2Jare\tyou\r\n doing?\u{7} "),
            "What [2Jare you doing?"
        );
        assert_eq!(printable("\u{1b}"), "");
    }

    #[test]
    fn each_server_gets_a_port_nobody_is_using() {
        let port = free_port().unwrap();
        assert_ne!(port, 0);
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }

    #[test]
    fn a_missing_server_program_is_unavailable() {
        let missing = Path::new("no-such-dir/whisper-server");
        assert!(matches!(
            WhisperServer::start(missing, missing, "yo", 1),
            Err(SpeechError::Unavailable(_))
        ));
    }

    #[test]
    fn the_request_switches_thinking_off_and_ends_with_the_text() {
        let request = request("Wetin dey happen?");
        assert_eq!(request["chat_template_kwargs"]["enable_thinking"], false);
        let messages = request["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2 + 2 * EXAMPLES.len());
        assert_eq!(messages.last().unwrap()["content"], "Wetin dey happen?");
    }
}
