# Saysee Milestone 2: Screen Reading — Implementation Plan

> **For agentic workers:** executed with opencode-delegate: Claude orchestrates and reviews, DeepSeek implements one task per worktree. Steps use checkbox (`- [ ]`) syntax.

**Goal:** On key down, read the focused window, pull out names and identifiers, give the best ones to Whisper, and show the user what was seen.

**Architecture:** A `context` module with a pure half (term extraction, app kind) and a Windows half (UI Automation reader on its own thread). Each dictation owns one `tokio::sync::watch` channel; the reader publishes a `Capture`, and the controller takes it at key up. The `dictation::step` state machine does not change. The transcriber turns ranked terms into prompt tokens.

**Tech Stack:** M1's, plus `windows` features `Win32_System_Com` and `Win32_UI_Accessibility`. No new crates.

**Spec:** `docs/superpowers/specs/2026-12-21-saysee-design.md` (Milestone 2).

## Global Constraints

- Screen text, terms and transcripts stay in memory: never on disk, never logged, not even at debug level. Raw screen text is dropped as soon as terms are extracted.
- Password field focused, or `IsPassword` cannot be read: collect nothing. Password elements met elsewhere in the window are skipped.
- Read budget `150` ms and `20_000` characters. Text near the caret comes first.
- Keep the top `300` terms; send at most `40` to Whisper, within `200` tokens (Whisper keeps only the last 224, so an overlong prompt would lose the best terms).
- Every reading failure degrades to plain dictation, with no error pill.
- Elevated windows, blocked apps and Saysee itself are never read.
- Correction, the bench and an editable app-kind map are M3/M4, not here.

## Decisions the spec left open

- **Word list:** SCOWL sizes 10, 20 and 35 (permissive licence), from the npm package `wordlist-english` 1.2.1, instead of a 20,000-word frequency list. It includes inflections, so "walking" is not mistaken for jargon.
- **Second read:** Chrome and Electron build their accessibility tree only after something asks for it, so a first read is often nearly empty. If it found under `200` characters and the key is still held, read once more after `400` ms.
- **Focus check per element:** M1 compares window handles, so moving between two text boxes on one web page goes unnoticed. M2 also compares UI Automation runtime ids. It blocks insertion only when the starting element was an Edit control and both ids are known, because ids are unreliable on a cold Chromium tree. With screen reading off, M1's check applies alone.
- **Blocked by default:** `1Password.exe`, `Bitwarden.exe`, `KeePass.exe`, `KeePassXC.exe`.

## Review Focus

1. Focus is in a password box → status `password`, no terms, dictation still works. (Task 2)
2. An app stops answering UI Automation → key up waits at most 150 ms more. (Tasks 2, 4)
3. A dictation is cancelled and another starts at once → the old window's terms never reach the new one. (Task 4)
4. Whisper echoes the glossary on near-silence → nothing is typed. (Task 3)
5. An M1 `settings.json` without the new fields → loads with screen reading on and default blocked apps, other settings intact. (Task 4)

## File map

| Path | Task | Responsibility |
|---|---|---|
| `src-tauri/src/context/mod.rs` | 0 | shared types |
| `src-tauri/src/context/common_words.txt`, `Cargo.toml` | 0 | word list, features |
| `src-tauri/src/context/terms.rs`, `app_kind.rs` | 1 | pure extraction, ranking, app kind |
| `src-tauri/src/context/uia.rs`, `src-tauri/examples/read_focus.rs` | 2 | UI Automation reader, timing probe |
| `src-tauri/src/voice/transcribe.rs`, `voice/prompt.rs` | 3 | prompt fitting, echo guard |
| `settings.rs`, `state.rs`, `dictation.rs`, `commands.rs`, `lib.rs`, `insert/*` | 4 | wiring |
| `src/settings/*`, `src/shared/*` | 5 | Screen reading section |

Tasks 1, 2, 3 and 5 touch disjoint files and run in parallel after Task 0. Task 4 follows 1–3.

---

### Task 0: Groundwork (Claude)

**Produces** (`context/mod.rs`; serialised enums and structs are camelCase):

```rust
pub enum AppKind { Code, Chat, Email, Prose }
pub enum Status { Ok, Off, AppBlocked, Password, Elevated, Unreadable }
pub enum Source { Focused { caret: Option<usize> }, Title, Window } // caret = byte offset in text
pub struct Snippet { pub source: Source, pub text: String }
pub struct ElementId { pub runtime_id: Vec<i32>, pub is_edit: bool }
pub struct RawRead { pub status: Status, pub snippets: Vec<Snippet>, pub focus: Option<ElementId>, pub elapsed_ms: u64 }
#[derive(Clone)]
pub struct Capture { pub status: Status, pub app_kind: AppKind, pub process_name: String, pub terms: Vec<String>, pub focus: Option<ElementId>, pub elapsed_ms: u64 }
#[derive(Clone, Serialize)]
pub struct ContextView { pub status: Status, pub app_kind: AppKind, pub process_name: String, pub terms: Vec<String>, pub prompt_terms: usize, pub elapsed_ms: u64 }
```

- [ ] Fetch the word list, check its licence, write lowercase sorted unique words one per line, and add the SCOWL notice to `THIRD_PARTY.md`.
- [ ] Add the two `windows` features and module stubs; `cargo check`; commit and push.

### Task 1: Terms and app kind (`.oc-tasks/terms.md`)

**Produces:** `pub fn extract(snippets: &[Snippet], limit: usize) -> Vec<String>` (best first), `pub fn is_common(word: &str) -> bool`, `pub fn app_kind(process: &str, title: &str) -> AppKind`.

Kinds and base scores:

| Kind | Rule | Base |
|---|---|---|
| Identifier | camelCase, multi-hump PascalCase, or snake_case; kebab-case only if a part is not common | 3 |
| Handle | `@` plus 2–30 of `[A-Za-z0-9_.-]`, not preceded by a letter or digit (so not e-mail domains) | 3 |
| Name | capitalised and not common, in any position | 3 |
| Common name | capitalised, common, not at a sentence start, **focused text only** ("Mark", not a "Save As" menu) | 1 |
| Word | lowercase letters, 4 or more, not common | 2 |

Score = base + `ln(count)` + closeness (focused: `2.0` at the caret falling linearly to `0.5` at 4,000 bytes away, `1.0` with no caret; title `1.5`; window `0`). Ties go to the earlier term. Reject terms outside 3–40 characters, with more than 3 digits, or with control characters. Weekdays and months count as common. Duplicates merge ignoring case and keep the highest-scoring spelling.

App kind ignores case. Code: `Code.exe`, `Cursor.exe`, `devenv.exe`, `idea64.exe`, `pycharm64.exe`, `webstorm64.exe`, `rustrover64.exe`, `sublime_text.exe`, `WindowsTerminal.exe`. Chat: `Discord.exe`, `slack.exe`, `ms-teams.exe`, `WhatsApp.exe`, `Telegram.exe`. Email: `OUTLOOK.EXE`, `olk.exe`, `thunderbird.exe`. Browsers (`chrome`, `msedge`, `firefox`, `brave`): email if the title contains "Gmail" or "Outlook", otherwise prose. Default prose.

- [ ] Failing tests, one per table row and rejection rule, plus:

```rust
assert_eq!(extract(&[focused("ask Priyanka why getUserById fails")], 300), ["Priyanka", "getUserById"]);
assert!(extract(&[window("File Edit View Save As")], 300).is_empty());
assert!(extract(&[focused("mail bob@example.com")], 300).iter().all(|t| !t.starts_with('@')));
assert_eq!(extract(&many_terms(500), 300).len(), 300);
// the term nearer the caret ranks first; multi-byte text and a caret inside a character do not panic
```

- [ ] Implement; `cargo test`, clippy clean; commit.

### Task 2: UI Automation reader (`.oc-tasks/uia.md`)

**Produces:** `pub fn read(foreground: isize, budget: Duration) -> RawRead`, `pub fn focused_element(timeout: Duration) -> Option<ElementId>`, and pure `pub fn push_capped(out: &mut Vec<Snippet>, s: Snippet, used: &mut usize, max: usize)`.

- [ ] Failing `push_capped` tests: stops at the cap, cuts on a character boundary, ignores blank text.
- [ ] Implement `read`, blocking, called on a dedicated thread:
  1. `CoInitializeEx` multithreaded, balanced by a drop guard. Create `CUIAutomation8` as `IUIAutomation2`, then set the connection and transaction timeouts to the budget.
  2. Get the focused element. Failure, or a foreground window that is no longer `foreground` → `Unreadable`. Its process is Saysee → `AppBlocked`. `IsPassword` true or failing → `Password`, with the element id but no snippets.
  3. Title snippet. Then focused text: TextPattern selection expanded by 80 lines before and 40 after, with the caret offset; else the document's first 8,000 characters; else ValuePattern, first 8,000.
  4. Breadth-first over the window with `FindAllBuildCache(TreeScope_Children)`, caching Name, IsOffscreen and IsPassword. Skip offscreen and password elements and their children. Check the deadline before every call.
- [ ] `focused_element` runs on its own thread and gives up at the timeout.
- [ ] `examples/read_focus.rs`: after a 3 s delay, prints status, elapsed ms, and snippet and character **counts** only, never text.
- [ ] `cargo test`, clippy clean; commit. Claude reads this file in full.

### Task 3: Whisper prompt (`.oc-tasks/prompt.md`)

**Produces:** `Transcriber::transcribe(self: &Arc<Self>, model_path: PathBuf, samples: Vec<f32>, terms: Vec<String>) -> Result<Transcript, String>` with `pub struct Transcript { pub text: String, pub prompt_terms: usize }`. In `prompt.rs`: `pub fn fit(terms: &[String], max_terms: usize, max_tokens: usize, count: impl Fn(&str) -> Option<usize>) -> (String, usize)` and `pub fn is_echo(text: &str, terms: &[String]) -> bool`.

- [ ] Failing tests:

```rust
assert_eq!(fit(&t(["Priyanka", "getUserById"]), 40, 200, words), ("Glossary: Priyanka, getUserById.".into(), 2));
assert_eq!(fit(&[], 40, 200, words), (String::new(), 0));
// stops before the first term that would pass max_tokens; stops at max_terms; count returning None gives ("", 0)
assert!(is_echo("Glossary: Priyanka, getUserById.", &terms));
assert!(is_echo("Priyanka, getUserById, Raman", &terms)); // 3+ listed terms in prompt order and nothing else
assert!(!is_echo("Priyanka", &terms));
assert!(!is_echo("Tell Priyanka it works", &terms));
```

- [ ] Implement. Count with `ctx.tokenize`; pass tokens with `params.set_tokens`, because `set_initial_prompt` leaks its string. An echo returns empty text. No terms means M1's behaviour exactly.
- [ ] `cargo test`, clippy clean; commit.

### Task 4: Wiring (`.oc-tasks/wiring-m2.md`)

**Consumes:** Tasks 1–3. **Produces:** the frontend contract below.

- `Settings` gains `screen_reading: bool` (default `true`) and `blocked_apps: Vec<String>` (defaults above) through a hand-written `Default`.
- `AppState` gains `context: Mutex<Option<watch::Receiver<Option<Capture>>>>` and `last_context: Mutex<Option<ContextView>>`.
- `context::start(target, title, &Settings) -> watch::Receiver<Option<Capture>>`: publishes `Off`, `AppBlocked` or `Elevated` at once without touching UI Automation; otherwise spawns the reader. It does the second read only while the receiver is alive.
- `StartRecording` stores a new receiver before the recorder starts. `CancelRecording` and a failed start drop it. `StopAndTranscribe` takes it out and waits at most `150` ms for a first value.
- After transcription, store the `ContextView` and emit it to the settings window only. Turning screen reading off clears it.
- `choose` gains `start_el: Option<&ElementId>, now_el: Option<&ElementId>` and returns `Overlay(FocusMoved)` when both exist, `start_el.is_edit`, and the runtime ids differ. `insert` gets the current id with a `100` ms timeout, and only if a starting id exists.

- [ ] Failing tests: M1 settings JSON loads with new defaults; `choose` for same id, different id, non-edit start and missing id; `wait_for_capture` returns a ready value, times out on none, and survives a dropped sender; `context::start` for off, blocked (ignoring case) and elevated.
- [ ] Implement; `cargo test`, clippy, `cargo build`; commit.

### Task 5: Screen reading section (`.oc-tasks/ui-m2.md`)

**Files:** `src/settings/ScreenReading.tsx` (new, with test), `Settings.tsx`, `settings.css`, `src/shared/*`.

- [ ] Failing tests: the toggle saves `screenReading`; adding and removing blocked apps saves; each status shows its line; terms split at `promptTerms`; a `context://last` event replaces the view; empty state.
- [ ] Implement to the design below; `pnpm typecheck`, `pnpm test`, `pnpm build`; commit.

### Task 6: Verify and push (Claude)

- [ ] Merge and push each task; full checks; `read_focus` timings against Notepad, VS Code and Chrome.
- [ ] Manual checklist with the user: a name on screen comes out spelled right in Notepad, VS Code and Chrome; password box; admin window; blocked app; switching text boxes on one page; screen reading off; the panel matches the window; M1's open checklist items.
- [ ] Update README and memory.

---

## Frontend contract

```ts
interface Settings { /* M1 fields */ screenReading: boolean; blockedApps: string[] }
type ContextStatus = "ok" | "off" | "appBlocked" | "password" | "elevated" | "unreadable";
type AppKind = "code" | "chat" | "email" | "prose";
interface ContextView { status: ContextStatus; appKind: AppKind; processName: string; terms: string[]; promptTerms: number; elapsedMs: number }
```

Command `get_last_context` → `ContextView | null`. Event `context://last` → `ContextView | null`.

## Design (impeccable, Operate mode)

A new section between Speech model and Typing, using M1's tokens, controls and spacing.

- **Heading** "Screen reading". Checkbox row: "Read the window I'm typing in", help "Names and code on screen get spelled right. Nothing is saved or sent anywhere."
- **Never read these apps:** same list and add row as Typing, placeholder `KeePass.exe`. Hidden while screen reading is off.
- **What it saw last time:** 13 px, 600 weight. Then one muted 12 px line by status:
  - ok: "Code.exe · code · 48 terms in 90 ms"
  - password: "You were in a password field, so nothing was read."
  - elevated: "That window runs as admin, so it can't be read."
  - appBlocked: "KeePass.exe is on your never-read list."
  - unreadable: "KeePass.exe didn't share its text." (with the real process name)
  - off: "Screen reading was off."
  - none yet: "Dictate something and the words Saysee picked up appear here."
- **Terms:** two plain comma-separated paragraphs, 13 px, line-height 1.5, wrapping anywhere. "Given to the speech model" in `--text`; "Also seen" in `--muted`, first 60 terms and then a "Show all 260" text button. No chips or cards. Omit a group that is empty.
