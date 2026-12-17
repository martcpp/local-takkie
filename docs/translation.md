# Captions: Nigerian Pidgin into English

Someone talks in Nigerian Pidgin on any Takkie app, and a computer running
the terminal app on the same channel shows what they said as English
captions. Speech to text and translation both run on that computer, with no
internet. Which models, and why, is in
[ADR 0017](adr/0017-pidgin-speech-to-text-and-translation.md).

```bash
takkie --translate pcm:en     # remembered in settings.toml
takkie --translate off        # and switched off again
```

Captions need about 4 GB of free memory and a models folder. Until
`cargo xtask models` exists, you fill that folder by hand, as below.

## What runs where

- **The talker's device does nothing new.** A phone or computer sends its
  voice as it always does, and nothing new goes on the wire, so every Takkie
  app can be the talker.
- **The computer that shows captions does the work.** It already decodes
  everyone on its channel. When someone lets go of the talk key, it hands
  that press to two programs it starts itself: whisper-server turns the
  Pidgin speech into Pidgin text, and llama-server turns that text into
  English.
- **Each caption** shows who spoke, how long the caption took, the English,
  and the Pidgin under it, so people can check it.
- Presses are captioned one at a time, in order. Up to 8 wait their turn; a
  press that comes when 8 are already waiting gets no caption. A press
  longer than 30 seconds is captioned in 30-second parts.
- Only the terminal app shows captions for now. The desktop and Android apps
  can talk to it.

## The models and their licences

| Part | What | Licence | Size |
| --- | --- | --- | --- |
| Speech to text | [Whisper Small for Pidgin](https://huggingface.co/Africanvoice/african_voices_naija_small), int8 | Apache 2.0 for the weights; the licence of its training data still has to be asked (ADR 0017) | 264 MB |
| Translation | [Gemma 4 E2B](https://huggingface.co/ggml-org/gemma-4-E2B-it-GGUF), Q4_0 | Apache 2.0 | 2.8 GB |
| Translation, for less memory | [Qwen 3.5 2B](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF), Q4_K_M | Apache 2.0 | 1.3 GB |
| Runs the speech model | [whisper.cpp](https://github.com/ggml-org/whisper.cpp)'s `whisper-server` | MIT | |
| Runs the translator | [llama.cpp](https://github.com/ggml-org/llama.cpp)'s `llama-server` | MIT | |

Each of these licences allows commercial use. None of the files is in this
repository or in Takkie's releases: they live in the models folder on your
computer.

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

## What it costs, and how good it is

Measured on the development laptop, an Intel i5-1145G7 with 4 cores and
15.7 GB of RAM, little of it free. The test sets and the method are in
ADR 0017.

| What | Result |
| --- | --- |
| Speech to text, 50 Pidgin clips | 27.1% word errors as recorded, 27.7% after Takkie's voice processing and Opus |
| Translation, 50 Pidgin clips | chrF++ 32.9 through Takkie with Gemma, 30.7 with Qwen. The speakers translated freely, so this ranks the models; it is not a grade |
| Memory | about 700 MB for speech to text, plus about 3.2 GB with Gemma or 2 GB with Qwen |
| One caption, inside Takkie | a 5.8-second message: the Pidgin text 15.6 s after it ended, the English 27.2 s after, with Qwen, while another program held the CPU at 100% |

That caption, word for word:

```text
heard:   on top di injury and her uncle no even carry her go hospital for treatment.
English: On top of the injury, her uncle even didn't carry her to the hospital for treatment.
```

What that means for someone reading the captions:

- Captions give the gist, not a transcript. Names and numbers can come out
  wrong, and most mistakes start in speech to text: a misheard name stays
  wrong in English.
- Pidgin has no fixed spelling, so the Pidgin line is spelled the way the
  model learned it.
- Takkie's radio path costs little: about one point of chrF++, and 0.6 to
  2.3 points of word errors.
- A caption comes 15 to 30 seconds after the message ends. Making it live,
  while the person is still talking, is the next epic (below).

Still to measure: the 20 radio sentences read into a phone by a native
speaker (E21.6), and time and memory on a phone (E21.4b).

## What happens to voices and text

- **Nothing is recorded.** Each press is held in memory until its caption
  is made, then dropped. No audio or text is written to disk.
- **Nothing leaves the computer.** Both model servers listen on 127.0.0.1
  only, on a port picked free at start, and stop when `takkie` does. The
  press goes to them inside the computer, and they need no internet.
- **Captions are shown, never logged.** A failed caption puts only the error
  in the log files.
- Text from the models has its control characters removed before it is
  shown, so it can't drive the terminal.
- On a private channel, the computer needs the passphrase like any other
  listener; captions never cover more than it can already hear.
- Captions cover everyone the computer hears on its channel. Tell the people
  on the channel when captions are on.

## What comes next

This first version captions a finished message, in one direction, on a
laptop. [E22](https://github.com/martcpp/local-takkie/issues/452) makes it
live and two-way: the talker's own device turns its speech into text while
the talk key is held, and each listener reads it in the language they
picked, Pidgin or English to start with. The plan after that is in
[ROADMAP.md](../ROADMAP.md#84-the-fellowship-year).
