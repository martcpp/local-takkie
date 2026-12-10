# 0017. Speech to text and translation for Nigerian Pidgin

- **Status:** Proposed (speech to text from E21.1, translation from E21.2)
- **Date:** 2026-11-21

## Context

E21 shows what someone says in Nigerian Pidgin as English captions, with no
internet, and the people who will use it mostly have phones, not laptops. The
first half of that is speech to text: Pidgin audio in, Pidgin text out. E21.1
asked which open model does it best after the voice has been through Takkie's
voice processing and Opus, how much of a phone it needs, and what it would
take to run it from Rust.

Any model we ship must allow commercial use, so that traders, clinics and
anyone else can build on Takkie. That rules out Meta's MMS and NLLB
(CC BY-NC 4.0).

How it was measured:

- 50 clips from the test split of
  [asr-nigerian-pidgin](https://huggingface.co/datasets/asr-nigerian-pidgin/nigerian-pidgin-1.0)
  (CC BY 4.0), every 18th of 892, so that they span the speakers: 313
  seconds of read news and everyday sentences.
- Each clip twice: as recorded, and through the voice lab (`lab send`):
  noise removal, even volume and clarity at their defaults, then Opus at
  32 kbit/s, decoded at the far end.
- Word and character errors after lower-casing and removing punctuation.
- Time per second of speech and peak memory on the development laptop, an
  Intel i5-1145G7 (4 cores) with 15.7 GB of RAM, little of it free. Peak
  memory is the whole measuring process, so it is a few hundred MB above
  what an app would need.

All three models were run in int8.

| Model | File | Word errors, as recorded | Word errors, through Takkie | Character errors | Time per second of speech, 4 threads | 2 threads | Peak memory |
| --- | --- | --- | --- | --- | --- | --- | --- |
| [Omnilingual ASR](https://github.com/facebookresearch/omnilingual-asr) CTC 300M v2, through sherpa-onnx | 366 MB | 59.7% | 62.0% | 24.5% | 0.21 s | 0.25 s | 820 MB |
| [Whisper Small for Pidgin](https://huggingface.co/Africanvoice/african_voices_naija_small), through CTranslate2 | 245 MB | 27.1% | 27.7% | 14.9% | 0.42 s | 0.48 s | 690 MB |
| [NaijaVox 2.0](https://huggingface.co/Axiveri/NaijaVox-2.0) (Whisper large-v3), through CTranslate2 | 1,551 MB | 14.7% | not run | 7.6% | 2.74 s | not run | 2,306 MB |

What the numbers say:

- NaijaVox is the most accurate by far, and matches its own published
  14.7% on this data. But it takes 2.7 seconds for each second of speech on
  this laptop, so a 5-second message would take 14 seconds, and it needs
  over 2 GB. It does not fit a phone.
- Omnilingual is fast and small, but it spells Pidgin by sound and runs
  words together ("an top di injury and arunko no iven karia go ospital for
  tweetmen" for "on top di injury her uncle no even carry her go hospital
  for treatment"). Too many errors to translate from.
- Whisper Small for Pidgin sits between them, and much of its error is
  spelling, not meaning: "already" where the reference has "alredi",
  "seventy" for "70", "ontop" for "on top". Pidgin has no fixed spelling. Its
  real mistakes look like "paul upwide" for "paul arkwright". Its model card
  claims 9.98% word errors on a test set it does not name; on this set it
  is 27.1%.
- Takkie's voice processing and Opus cost 0.6 to 2.3 points of word errors.
  The radio path is not what limits recognition.
- Its 2-thread speed is close to its 4-thread speed, which is the better
  guide to a phone's cores. A phone core is slower than a laptop core, so
  the phone itself still has to be measured: E21.4b does that, since it
  builds the Android runtime anyway. NaijaVox through Takkie was not run:
  with the laptop short of memory it slowed to a crawl, and NaijaVox is
  ruled out by its speed already.

Other findings:

- The fine-tune answers to Whisper's Yoruba token (`<|yo|>`): language
  detection picked it for all 50 Pidgin clips, so the prompt fixes it and
  skips detection. Its published `tokenizer.json` is an empty stub; it uses
  Whisper Small's own vocabulary (51,865 tokens), so the base model's
  tokenizer fits.
- CTranslate2's default Intel MKL backend failed to allocate memory when
  loading either Whisper model on this laptop; its oneDNN backend
  (`CT2_USE_MKL=0`) loaded and ran them.
- Run through PyTorch in bfloat16, NaijaVox took about 70 seconds per clip:
  this processor has no native bfloat16.
- Two other small Pidgin models were left out on their own published
  numbers: Moonshine Tiny for Pidgin (54.9% word errors on the same
  dataset) and a Whisper Tiny for Nigerian languages (86%). Gemma 4 E2B,
  which takes audio and is built for phones, is measured in E21.2, straight
  from the audio to English.

### Translation (E21.2)

The second half turns the Pidgin text into English. E21.2 asked which small
open model does that best, whether one model can go straight from Pidgin
audio to English and skip the text, and what each costs.

NLLB, the usual open translator, is CC BY-NC 4.0 and ruled out above. The
candidates are two small instruction models that llama.cpp runs on phones,
both Apache 2.0 by their GGUF metadata:

- [Gemma 4 E2B](https://huggingface.co/google/gemma-4-E2B-it), in Q4_0. It
  also takes audio, so it is tried both ways.
- [Qwen 3.5 2B](https://huggingface.co/Qwen/Qwen3.5-2B), in Q4_K_M.

How it was measured:

- 50 Pidgin clips from the dev split of
  [NaijaS2ST](https://huggingface.co/datasets/McGill-NLP/NaijaS2ST)
  (CC BY 4.0), every 30th of rows 6,000 to 7,499: people reading English
  sentences, mostly news, out in their own Pidgin, about 8 seconds each. The
  English sentence each one was read from is the reference.
- Each clip as recorded and through the voice lab, as above. Whisper Small
  for Pidgin made the Pidgin text for the two-step paths.
- llama.cpp's `llama-server` (b13002), 4 threads, temperature 0, a short
  instruction and four Pidgin examples, thinking switched off.
- chrF++ against the English reference, lower-cased. The speakers
  translated freely, so even a perfect translation of what they said scores
  far below 100: the numbers rank the paths, they are not a grade.
- Answers left in Pidgin: answers with words like "dey", "wey" or "di",
  found by a word list, so a rough count.
- Speed and peak memory of the server on the same laptop. It had under
  1.5 GB free and other work running at times, so the same model's speed
  varied up to three times between runs. Treat speeds as rough.

| Path | Model files | chrF++, as recorded | chrF++, through Takkie | Answers left in Pidgin | Time to translate one sentence | Peak memory |
| --- | --- | --- | --- | --- | --- | --- |
| Whisper Small, then Gemma 4 E2B | 2,841 MB | 33.5 | 32.9 | 0 of 50 | 5.9 to 12.6 s | 3,220 MB |
| Whisper Small, then Qwen 3.5 2B | 1,281 MB | 31.8 | 30.7 | 3 of 50 | 2.8 to 8.4 s | 1,955 MB |
| Gemma 4 E2B straight from the audio | 2,841 MB + 557 MB audio encoder | 27.1 | 26.5 | 14 to 17 of 50 | 12.1 to 15.3 s, audio included | 3,291 MB |

Gemma's text runs had its audio encoder loaded too; text alone does not
need it. Whisper Small adds its 245 MB and about 700 MB of memory to the
two-step paths.

What the numbers say:

- Two steps beat one. Straight from the audio, Gemma often answers in
  Pidgin rather than English and mishears more ("11th-grade artists from
  Ile-Ife" for "62 artists from 11 countries"). It scores 6 points below
  the two-step paths and is no faster.
- Gemma's English is the most fluent, it translated every sentence, and
  Takkie's radio path cost it 0.6 points.
- Qwen is close behind on the score, at half the size and memory, but it is
  more literal, it left 3 answers in Pidgin, and the radio path cost it 1.1
  points.
- Most of what is left wrong comes from speech to text: a misheard name
  stays wrong in English ("Sadu Kamala" for "Seydou Camara", "Ozze" for
  "Also Known As"). Better speech to text would help more than a bigger
  translator.
- Both models think aloud by default. Before thinking was switched off
  (`"chat_template_kwargs": {"enable_thinking": false}` in the request and
  `--reasoning-budget 0` on the server), 9 of Gemma's 50 answers were its
  reasoning instead of a translation.
- On this laptop, short of memory, a caption for an 8-second message came
  10 to 20 seconds after it ended. E21.4b measures that inside Takkie, and
  on the phone.

## Decision

Whisper Small for Pidgin (`Africanvoice/african_voices_naija_small`,
Apache 2.0), quantised to int8, is the speech-to-text model for E21. It is
the only candidate both accurate enough to translate from and small enough
to have a chance on a phone.

Whisper Small's Pidgin text is translated by Gemma 4 E2B (Apache 2.0,
Q4_0), with the instruction and examples kept in `takkie-speech`. Qwen 3.5
2B is the smaller option for a device that can't hold Gemma: the app runs
whichever model is in its models folder, with the same prompt, so changing
costs nothing. Gemma straight from the audio is not used.

NaijaVox stays the accuracy reference, and an option for a strong device
that translates for everyone nearby. Omnilingual is not used for Pidgin, but
it covers 1,600 languages, and stays the starting point for languages with
no fine-tuned model.

The runtime is chosen in E21.4b with an Android build. CTranslate2 works on
Windows but has no packaged Android build; whisper.cpp (Rust: `whisper-rs`)
and sherpa-onnx (an official Rust crate with Android libraries) both run
Whisper models on phones.

## Consequences

- Each device that transcribes needs the 245 MB model and about 700 MB of
  memory while it works.
- Captions spell Pidgin the way the model learned it, which is not always
  the way a given reader would.
- The model's weights are Apache 2.0, but its card does not say under what
  licence its training data was shared. That has to be asked of EqualyzAI
  and African Voices before it ships.
- The Yoruba prompt token is a quirk of this fine-tune, written down here
  and in the code.
- A device that translates needs about 3 GB more memory with Gemma, or 2 GB
  with Qwen. That is a laptop or a phone with memory to spare; elsewhere
  Qwen, or the strongest device in the room, has to do it.
- Captions give the gist, not a transcript: names and numbers can come out
  wrong. The app shows the Pidgin next to the English so people can check.

## Reconsider if

- On the test phone a 5-second message takes much longer than 5 seconds to
  transcribe. Then the strongest device in the room transcribes for everyone,
  and a smaller Pidgin model becomes fellowship-year work.
- The 20 radio sentences, once recorded, score much worse than this test set.
- A better small Pidgin model is published, or NaijaVox gets a smaller
  version.
- On the test phone Gemma does not fit, or takes much longer than the
  message to translate. Then Qwen is the default.
- An open Pidgin-to-English translator that allows commercial use is
  published.
