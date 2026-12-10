# Captions: Nigerian Pidgin into English

The terminal app can show what other people say as English captions. Speech
to text and translation both run on your own computer, with no internet:
`takkie` starts two model servers on 127.0.0.1 and nothing leaves the
machine. Which models, and why, is in
[ADR 0017](adr/0017-pidgin-speech-to-text-and-translation.md).

```bash
takkie --translate pcm:en     # remembered in settings.toml
takkie --translate off        # and switched off again
```

Captions need about 4 GB of free memory and a models folder. Until
`cargo xtask models` exists, you fill that folder by hand, as below.

## The models folder

```text
models/
  whisper/
    whisper-server(.exe)   and the libraries next to it
    model.bin              Whisper Small for Pidgin, in whisper.cpp's format
  llama/
    llama-server(.exe)     and the libraries next to it
    model.gguf             the translator
```

`takkie` looks for it in its data folder, or wherever `--models` or
`TAKKIE_MODELS` points:

| System | Data folder |
| --- | --- |
| Windows | `%APPDATA%\takkie\data\models` |
| Linux | `~/.local/share/takkie/models` |
| macOS | `~/Library/Application Support/takkie/models` |

If anything is missing, the Events Log says which file and captions stay off.

## Filling it

1. **whisper-server.** Take a whisper.cpp release (tested: `b5907`,
   `whisper-bin-x64.zip` on Windows) and copy everything in it into
   `whisper/`.
2. **The Pidgin speech model.** Whisper Small for Pidgin
   ([Africanvoice/african_voices_naija_small](https://huggingface.co/Africanvoice/african_voices_naija_small),
   Apache 2.0) is published for Hugging Face Transformers, so it has to be
   converted once, with Python, PyTorch and Transformers installed:
   - Its own tokenizer files are empty stubs. Copy `vocab.json` and
     `added_tokens.json` from
     [openai/whisper-small](https://huggingface.co/openai/whisper-small)
     into the model's folder; it uses the same vocabulary.
   - Run whisper.cpp's `models/convert-h5-to-ggml.py <model folder>
     <a clone of openai/whisper> <output folder>`, then
     `whisper-quantize ggml-model.bin model.bin q8_0`, and put
     `model.bin` in `whisper/`.
3. **llama-server.** Take a llama.cpp release (tested: `b13002`,
   `llama-b13002-bin-win-cpu-x64.zip` on Windows) and copy everything in it
   into `llama/`.
4. **The translator.** Put one of these in `llama/` as `model.gguf`
   (both Apache 2.0):
   - Gemma 4 E2B, `gemma-4-E2B-it-Q4_0.gguf` from
     [ggml-org/gemma-4-E2B-it-GGUF](https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF):
     the better English, 2.8 GB.
   - Qwen 3.5 2B, `Qwen3.5-2B-Q4_K_M.gguf` from
     [unsloth/Qwen3.5-2B-GGUF](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF):
     for a machine with less memory, 1.3 GB.

The speech model answers to Whisper's Yoruba language code (`yo`), not to
a Pidgin one; `takkie` asks for it that way.

## Privacy

- Both servers listen on 127.0.0.1 only, on a port picked free at start,
  and stop when `takkie` does.
- Captions are shown, never written to the log files.
