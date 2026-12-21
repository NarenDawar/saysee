# Saysee — design

Date: 2026-12-21. Status: approved 2026-12-21.

## Intent

A free, open-source, fully local push-to-talk dictation app for Windows:
hold a key, speak, and clean text appears in whatever app has focus.

There are already about ten free local dictation apps (Handy, Whisper
Local, Wisper, OpenWhispr, TypeWhisper and more). They all do the same
thing: Whisper transcribes, then an optional model cleans up. **This one
reads the screen it is typing into.** At the moment you press the key,
it reads the focused window's text through Windows UI Automation, pulls
out names, jargon and code identifiers, and uses them so they come out
spelled right: "tell Priyanka the get user by id call fails" becomes
"Tell Priyanka the `getUserById` call fails" in VS Code. It also picks a
writing style for the kind of app: chat, email, code or plain prose.
Wispr Flow does a cloud version of this. No local app does.

Why build it: it's cool, people would actually use it, and it stands
apart from a crowded field. Success means a public repo with a headline
number that proves the angle (for example, "spells on-screen names and
identifiers right 9 times in 10, against 4 in 10 without screen
reading"), a Windows installer people can run, and the author using it
every day.

## Goals (v1)

1. Hold a hotkey, speak, release: text is inserted into the focused app.
   A 10-second clip on a mid-range CPU, without cleanup, should finish in
   about 1.5 s.
2. Screen reading: the focused window's text feeds both the Whisper
   prompt and a correction pass after transcription.
3. Per-app style: code, chat, email or prose, chosen from the app's
   process name and editable by the user.
4. A "what it saw" panel showing the terms captured on the last
   dictation, for trust, debugging and demos.
5. An eval harness that measures how often terms are spelled right, with
   and without screen reading. Its numbers go in the README.
6. Everything runs on the PC. Works with no LLM installed; the cleanup
   model is optional.

## Non-goals (v1)

Mac or Linux. Live text as you speak (streaming). Voice editing of
selected text (likely v2). Meeting transcription. Cloud models, accounts
or telemetry. Languages other than English. A full voice-command system
like Talon.

## Anti-goals (failure even if it "works")

- Any audio, screen text or transcript leaves the PC or is written to
  disk (the "what it saw" panel stays in memory and is cleared on exit).
- Text lands in the wrong window, or the user's clipboard is destroyed.
- The optional cleanup model changes what the user meant (adds claims,
  drops content).
- Slower than just typing it.
- Reads password fields.

## Constraints

- Windows 10 and 11. Windows UI Automation cannot read windows running
  as administrator from a normal-rights app (UIPI). In that case it
  degrades to plain dictation; it is never run elevated.
- Whisper's initial prompt holds about 224 tokens, so terms must be
  ranked and cut.
- Screen reading must not slow dictation: it runs in parallel with
  recording, within a hard time budget.
- Some apps expose little through UI Automation (games, some Electron
  apps, canvas apps). It must degrade quietly.
- Code comes from DeepSeek (through opencode-delegate) working from
  Claude-written plans, so modules need clear seams and unit tests.

## Approaches considered

- **A. A new Tauri 2 + Rust app built from Nart's parts (chosen).** Reuse
  Nart's tested voice code (`src-tauri/src/voice/record.rs`, `cpal`
  microphone capture to 16 kHz mono; `transcribe.rs`, whisper-rs with
  idle unload and no-speech filtering), its model download and checksum
  pattern, and its llama-server runner (`engine/sidecar.rs`: loopback,
  random port and key, restart watcher). Pros: owned design, a clear
  identity, familiar code. Cons: rebuilds basics Handy already has.
- **B. Fork Handy (MIT, Tauri + Rust) and add screen reading.** Basics
  free on day one, plus Mac and Linux, but it would always be "Handy plus
  one feature". That would be better as an upstream PR. Rejected.
- **C. Python with faster-whisper.** Slower start, poor Windows
  packaging, throws away the existing Rust code. Rejected.

## Design

### Flow of one dictation

```
key down ─┬─> record (cpal, in memory)
          └─> context: read the focused window (≤150 ms) -> terms, app kind
key up ───> transcribe (whisper, initial prompt = top terms)
         -> correct (match words against terms by sound and spelling)
         -> polish (optional local LLM, style for the app kind, guarded)
         -> insert into the element that had focus at key down
```

### Modules (Rust, `src-tauri/src/`)

- **hotkey** — hold-to-talk through a low-level keyboard hook
  (`WH_KEYBOARD_LL`) so a single key can be held. Default: Right Ctrl
  held. A toggle mode (press to start, press to stop) is also offered.
  The hook only watches the chosen key and never logs keystrokes. It
  passes the key through. If another key is pressed while it is held
  (Right Ctrl+C), that's a shortcut, not dictation: the recording is
  cancelled quietly. Holds under 250 ms are ignored. Recording stops at
  Nart's 120 s cap.
  *(My call: Nart's global-shortcut plugin can't hold a lone modifier.)*
- **record** — copied from Nart, branding strings changed.
- **context** — on key down, runs on its own thread:
  1. Get the focused element and its top-level window through UI
     Automation (`windows` crate, `Win32_UI_Accessibility`). Skip it
     entirely if the element is a password field (`IsPassword`).
  2. Collect text: window title, the focused element's value or text
     (TextPattern, or ValuePattern), then visible named elements in the
     window, breadth-first, until 150 ms or 20,000 characters.
  3. Extract terms: code identifiers (camelCase, PascalCase,
     snake_case, kebab-case), capitalised words not at a sentence start,
     @handles, and any word not in a bundled list of the 20,000 most
     common English words.
  4. Rank by rarity, count, and closeness to the caret or focused
     element. Keep the top 300 for correction and the top ~40 (prompt
     budget) for Whisper.
  5. App kind from the process name, using a built-in, user-editable map
     (for example `Code.exe`, `devenv.exe`, `idea64.exe` → code;
     `Discord.exe`, `slack.exe`, `ms-teams.exe` → chat; `OUTLOOK.EXE` →
     email; browsers → prose, unless the window title matches a rule
     such as "Gmail" → email). Default: prose.
- **transcribe** — Nart's, plus the initial prompt built from terms
  ("Glossary: Priyanka, getUserById, …"). The default model is the bigger
  `ggml-small.en-q5_1` (better accuracy); `base` is offered for slow
  PCs. *(My call; the eval decides the default.)* First run downloads
  the chosen model (pinned URL, SHA-256) with progress in the settings
  window. Until it's done, the hotkey shows "model downloading" in the
  pill.
- **correct** — for each window of 1–4 transcript words, compare against
  each term by phonetic key (Double Metaphone) and normalised edit
  distance. Code identifiers are first split into words ("getUserById" →
  "get user by id"), so a spoken run of words can collapse into the
  identifier. Replace only above a confidence threshold, and only form
  identifiers when the app kind is code. Pure functions, heavily
  unit-tested.
- **polish** (optional, off until a model is downloaded) — a small
  instruct model (about 1.5B, Q4) through a llama-server runner taken
  from Nart. The prompt holds the style for the app kind, the term list,
  and a rule to fix punctuation, casing and filler words only. A guard
  falls back to the corrected raw text if the output takes longer than
  1.5 s, if its length ratio is outside 0.7–1.3, or if it adds content
  words that are in neither the transcript nor the terms.
- **insert** — remembers the focused element at key down. At the end, if
  focus has moved to a different element, it does not type; the text is
  shown in the overlay with a Copy button. Otherwise: save the clipboard
  text, set the new text, send Ctrl+V with `SendInput`, then restore the
  clipboard after about 300 ms. Per-process fallback: type the text with
  `SendInput` Unicode for apps that block paste. Admin windows block
  `SendInput` too (UIPI), so for those the text goes to the overlay with
  Copy. *(Known limit: v1
  restores text clipboard contents only. A clipboard that held an image
  is said in the README.)*
- **ui** — tray icon and menu; a small floating pill near the bottom of
  the screen showing listening / thinking / done and the mic level; a
  settings window (hotkey, mode, microphone, speech model, cleanup on or
  off, app-kind map, screen reading on or off); the "what it saw" panel.
  Designed with the impeccable skill.

### Privacy

Audio, screen text, terms and transcripts live in memory only. No
network access except model downloads from pinned URLs with SHA-256
checks (Nart's pattern). Screen reading can be turned off globally and
per app.

### Eval harness (the differentiation proof)

A `bench/` folder of cases. Each case has a WAV recording, a
screen-context fixture (the text a screen reading would have returned,
saved as JSON), the expected text, and the target terms. A CLI runs every
case in three setups: plain Whisper; with the prompt only; with prompt
and correction (and with polish if a model is present). It reports term
accuracy, word error rate, and latency. Start with about 30 cases the
author records across code, chat and email scenes. The README headline
comes from here.

### Testing

Unit tests for term extraction, ranking, app-kind mapping, the matcher,
the polish guard, and clipboard save and restore logic. The eval harness
covers quality. A manual Windows checklist covers the hook, insertion
into Notepad, VS Code, Chrome (Gmail), Discord, Windows Terminal and an
admin window, focus changes mid-dictation, and password fields.

## Milestones (each ends pushed to GitHub)

1. **Basic dictation** — repo, Tauri shell, hotkey, record, transcribe,
   insert, tray and pill. Usable daily, with no screen reading yet.
2. **Screen reading** — context module, Whisper prompt, "what it saw"
   panel.
3. **Correction and eval** — matcher, bench harness, first numbers.
4. **App styles and polish** — app-kind map in settings, optional
   cleanup model with guard.
5. **Release** — installer (Tauri NSIS), README with numbers and a demo
   GIF, v0.1.0.

## Workflow

Each milestone gets a plan from superpowers:writing-plans, run in a fresh
conversation with Claude orchestrating and DeepSeek implementing through
opencode-delegate. The repo is created and pushed before milestone 1's
code. Every task commit is pushed.

## Left to the builder

Exact thresholds and ranking weights (tune against the bench); crate
choices for Double Metaphone and edit distance; the exact time and
character budgets; pill and settings visuals; the word-frequency list
source (it must be freely licensed).

## Decided by the author

- Name: Saysee. Public GitHub repo, MIT license, from the first commit.
