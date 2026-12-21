# Saysee Milestone 1: Basic Dictation — Implementation Plan

> **For agentic workers:** executed with opencode-delegate: Claude orchestrates and reviews, DeepSeek implements one task per worktree. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Hold a key, speak, release: text lands in the focused Windows app. No screen reading yet.

**Architecture:** Tauri 2 app with no main window: a tray icon, a hidden settings window and a transparent, non-focusable pill window. A low-level keyboard hook feeds a pure hotkey state machine; a dictation controller runs record (cpal) → transcribe (whisper-rs) → insert (clipboard + `SendInput`). Voice code is copied from Nart.

**Tech Stack:** Rust 2024, Tauri 2.12, whisper-rs 0.16, cpal 0.18, `windows` 0.62, reqwest 0.13, React 19 + TypeScript + Vite + Vitest, pnpm.

**Spec:** `docs/superpowers/specs/2026-12-21-saysee-design.md` (Milestone 1).

## Global Constraints

- Audio, transcripts and keystrokes are never written to disk or logged. Settings (no text content) are the only file Saysee writes besides models.
- No network except model downloads from pinned URLs with SHA-256 checks.
- Never run elevated. Admin windows (UIPI) get the overlay with Copy, never a silent failure.
- The keyboard hook never swallows keys (always `CallNextHookEx`), never records which keys were pressed, and ignores injected events.
- Holds under `250` ms are ignored; recording caps at Nart's `MAX_SECONDS = 120`.
- Clipboard restored about `300` ms after paste; text only (image clipboards are a known limit).
- Default hotkey Right Ctrl, hold mode. Default model `ggml-small.en-q5_1`; `ggml-base.en-q5_1` offered.
- Models pinned to whisper.cpp commit `5359861c739e955e79d9a303bcbc70fb988958b1`:
  - small: `ggml-small.en-q5_1.bin`, sha256 `bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30`, `190098681` bytes.
  - base: `ggml-base.en-q5_1.bin`, sha256 `4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f`, `59721011` bytes.
- Conventions for implementers live in `AGENTS.md`.

## Review Focus

1. Saysee's own injected Ctrl+V / Unicode keystrokes reach the hook → must be ignored, or every paste cancels itself. (Task 1 hook: `LLKHF_INJECTED` check; manual checklist.)
2. Focus moves to another window while Whisper runs → text must not be typed there; overlay with Copy. (Task 2 `choose` test.)
3. User copies something during the 300 ms restore window → their new clipboard must survive. (Task 2 `finish_paste` sequence test.)
4. Hotkey pressed before a model is installed or while it downloads → a message, nothing recorded, no hang. (Task 4 controller test.)
5. Silence or a cancelled shortcut (Right Ctrl+C) → nothing typed, pill hides, clipboard untouched. (Task 1 machine test, Task 4 controller test.)

## File map

| Path | Owner | Responsibility |
|---|---|---|
| `src-tauri/src/voice/record.rs`, `transcribe.rs` | Task 0 (copied from Nart) | mic capture to 16 kHz mono; whisper |
| `src-tauri/src/voice/model.rs` | Task 3 | speech model catalog |
| `src-tauri/src/download.rs` | Task 3 | resumable, checksum-verified download |
| `src-tauri/src/hotkey/mod.rs` | Task 1 | pure hold/toggle state machine |
| `src-tauri/src/hotkey/hook.rs` | Task 1 | `WH_KEYBOARD_LL` thread |
| `src-tauri/src/insert/mod.rs` | Task 2 | pure insert decision + clipboard session logic |
| `src-tauri/src/insert/win.rs` | Task 2 | Win32 focus capture, clipboard, `SendInput` |
| `src-tauri/src/settings.rs`, `dictation.rs`, `tray.rs`, `pill.rs`, `commands.rs`, `lib.rs` | Task 4 | settings file, controller, tray, pill window, Tauri commands, wiring |
| `src/settings/*`, `src/pill/*`, `src/shared/*` | Task 5 | settings window and pill UI |

Tasks 1, 2, 3 and 5 touch disjoint files and run in parallel. Task 4 runs after 1–3 merge.

---

### Task 0: Scaffold (done by Claude)

- [x] Tauri 2 React-TS scaffold, two windows (`settings` hidden, `pill` transparent/non-focusable), multi-page Vite, Vitest + Testing Library.
- [x] Nart `record.rs` / `transcribe.rs` copied, branding changed, language forced to `en`.
- [x] `Cargo.toml` with every M1 dependency and `windows` feature; module stubs declared in `lib.rs`; `AGENTS.md`.
- [ ] `cargo check`, `pnpm typecheck`, `pnpm build` green; commit and push.

### Task 1: Hotkey (spec `.oc-tasks/hotkey.md`)

**Files:** `src-tauri/src/hotkey/mod.rs`, `src-tauri/src/hotkey/hook.rs`.

**Produces:**
```rust
// hotkey/mod.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum Mode { #[default] Hold, Toggle }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum Trigger { #[default] RightCtrl, RightAlt, RightShift, ScrollLock }
impl Trigger { pub fn vk(self) -> u32 } // 0xA3, 0xA5, 0xA1, 0x91
pub enum KeyEvent { TriggerDown(u64), TriggerUp(u64), OtherDown(u64) } // u64 = ms timestamp
pub enum Action { Start, Stop, Cancel }
pub const MIN_HOLD_MS: u64 = 250;
pub struct Machine;  // new(mode), set_mode(mode) (also resets), reset(), on_event(KeyEvent) -> Option<Action>
// hotkey/hook.rs (windows)
pub fn start(trigger: Trigger, mode: Mode, on_action: Box<dyn Fn(Action) + Send + Sync>) -> Result<(), String>
pub fn configure(trigger: Trigger, mode: Mode)
pub fn reset()
```

Machine rules — Hold: Idle+TriggerDown→`Start`, Held(since). Held+TriggerDown (auto-repeat)→none. Held+OtherDown→`Cancel`, Suppressed. Held+TriggerUp→`Cancel` if held < 250 ms else `Stop`; Idle. Suppressed+TriggerUp→Idle. Toggle: Idle+TriggerDown→`Start`, StartPress. StartPress+OtherDown→`Cancel`, Suppressed. StartPress+TriggerUp→Recording. Recording+TriggerDown→`Stop`, StopPress. StopPress+TriggerUp→Idle. Everything else→none.

- [ ] Tests first (one per rule above, plus `reset` returns to Idle), run, see them fail.
- [ ] Implement machine; tests pass.
- [ ] Implement hook thread; `cargo clippy --all-targets` clean; commit.

### Task 2: Insert (spec `.oc-tasks/insert.md`)

**Files:** `src-tauri/src/insert/mod.rs`, `src-tauri/src/insert/win.rs`.

**Produces:**
```rust
pub struct Target { pub foreground: isize, pub focus: isize, pub process_name: String, pub elevated: bool }
#[derive(Serialize)] #[serde(rename_all = "camelCase")] pub enum OverlayReason { FocusMoved, Elevated, Failed }
pub enum Method { Paste, Type, Overlay(OverlayReason) }
pub fn choose(at_start: &Target, now: &Target, type_processes: &[String]) -> Method
pub trait Clipboard { fn get_text(&mut self) -> Option<String>; fn set_text(&mut self, s: &str) -> Result<(), String>; fn clear(&mut self) -> Result<(), String>; fn sequence(&self) -> u32; }
pub struct PasteSession { pub saved: Option<String>, pub sequence_after_set: u32 }
pub fn begin_paste(c: &mut impl Clipboard, text: &str) -> Result<PasteSession, String>
pub fn finish_paste(c: &mut impl Clipboard, session: PasteSession)
pub fn utf16_units(text: &str) -> Vec<u16> // "\n" -> handled by caller as Enter; returns units with '\r' removed
// insert/win.rs
pub fn capture_target() -> Target
pub fn insert(text: &str, at_start: &Target, type_processes: &[String]) -> Method
pub fn copy_text(text: &str) -> Result<(), String>
```

- [ ] Tests first: `choose` (focus moved, foreground moved, elevated, type list case-insensitive, default paste); `begin/finish_paste` with a fake clipboard (restores saved text; clears when nothing saved; leaves clipboard alone when sequence changed); `utf16_units` (emoji surrogate pair, `\r\n`).
- [ ] Implement pure parts; tests pass.
- [ ] Implement `win.rs`; clippy clean; commit.

### Task 3: Model catalog + download (spec `.oc-tasks/download.md`)

**Files:** `src-tauri/src/voice/model.rs`, `src-tauri/src/download.rs`.

**Produces:**
```rust
// voice/model.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum SpeechModel { #[default] Small, Base }
pub struct ModelInfo { pub file: &'static str, pub url: &'static str, pub sha256: &'static str, pub size_bytes: u64, pub label: &'static str }
impl SpeechModel { pub const ALL: [SpeechModel; 2]; pub fn info(self) -> &'static ModelInfo }
pub fn path(models_dir: &Path, m: SpeechModel) -> PathBuf
pub fn installed(models_dir: &Path, m: SpeechModel) -> bool // exists && len == size_bytes
// download.rs
pub struct Progress { pub downloaded: u64, pub total: u64 }
pub async fn download_verified(client: &reqwest::Client, url: &str, dest: &Path, sha256_hex: &str, total: u64, cancel: CancellationToken, on_progress: impl FnMut(Progress) + Send) -> Result<(), String>
pub const CANCELLED: &str = "cancelled";
```

- [ ] httpmock tests first: success writes `dest` and removes `.part`; checksum mismatch → Err, no `dest`, no `.part`; existing `.part` resumes with `Range: bytes=N-`; cancel → Err(`CANCELLED`), `.part` kept; server 500 → Err. Catalog tests: `installed` false for wrong size.
- [ ] Implement; tests pass; commit.

### Task 4: Wiring — settings, controller, tray, pill window, commands (spec `.oc-tasks/wiring.md`)

**Files:** create `src-tauri/src/pill.rs`, `src-tauri/src/commands.rs`; fill `settings.rs`, `dictation.rs`, `tray.rs`; modify `lib.rs`.

**Consumes:** Tasks 1–3 interfaces; `voice::record::Recorder::{start, stop, cancel}`, `voice::record::list_devices`, `voice::transcribe::Transcriber::transcribe`.

**Produces (frontend contract, also used by Task 5):** see "Frontend contract" below.

- [ ] Tests first: settings load (missing file → defaults; corrupt → defaults; round trip); controller decisions as a pure `step(state, event) -> (state, effects)` covering Review Focus 4 and 5.
- [ ] Implement; `cargo test`, clippy, `pnpm tauri build --debug --no-bundle` succeed; commit.

### Task 5: Settings window + pill UI (spec `.oc-tasks/ui.md`)

**Files:** `src/settings/*`, `src/pill/*`, `src/shared/*` (types, invoke wrappers, tokens CSS).

- [ ] Component tests first with mocked `@tauri-apps/api` (pill renders each state; level drives bar heights; Copy calls `copy_text` then `dismiss_pill`; settings change calls `save_settings`; download button calls `download_model`; progress event updates the bar).
- [ ] Implement to the design below; `pnpm typecheck`, `pnpm test`, `pnpm build` pass; commit.

### Task 6: Verify and push (Claude)

- [ ] Merge all, full checks, run the app, manual checklist: Notepad, VS Code, Chrome, Discord, Windows Terminal (typed list), admin window (overlay), focus change mid-dictation, Right Ctrl+C cancel, sub-250 ms tap ignored, toggle mode, 120 s cap.
- [ ] Push; update memory.

---

## Frontend contract

TS types mirror Rust serde (camelCase).

```ts
type Trigger = "rightCtrl" | "rightAlt" | "rightShift" | "scrollLock";
type Mode = "hold" | "toggle";
type SpeechModel = "small" | "base";
interface Settings { trigger: Trigger; mode: Mode; microphone: string; speechModel: SpeechModel; typeProcesses: string[] }
interface ModelStatus { model: SpeechModel; label: string; sizeBytes: number; installed: boolean; downloading: boolean }
interface ModelProgress { model: SpeechModel; downloaded: number; total: number; state: "running" | "done" | "failed" | "cancelled"; message: string | null }
type PillState =
  | { kind: "hidden"; seq: number }
  | { kind: "listening"; seq: number }
  | { kind: "thinking"; seq: number }
  | { kind: "done"; seq: number }
  | { kind: "message"; seq: number; text: string; tone: "info" | "error" }
  | { kind: "copy"; seq: number; text: string; reason: "focusMoved" | "elevated" | "failed" };
```

Commands (`invoke` name → args → result): `get_settings` → `{}` → `Settings`; `save_settings` → `{ settings }` → `Settings`; `list_microphones` → `{}` → `string[]`; `model_status` → `{}` → `ModelStatus[]`; `download_model` → `{ model }` → `void`; `cancel_download` → `{}` → `void`; `copy_text` → `{ text }` → `void`; `dismiss_pill` → `{ seq }` → `void`.

Events: `pill://state` (PillState), `pill://level` (`{ level: number }`, RMS 0..1), `model://progress` (ModelProgress). The pill also calls `get_pill_state` → `{}` → `PillState` on mount.

Backend owns pill window visibility: it shows the window for every state except `hidden` and hides it on `hidden` or on `dismiss_pill` with the current `seq` (older seq ignored). The frontend's timers call `dismiss_pill`: `done` 900 ms, `message` 3000 ms, `copy` 12000 ms or right after Copy.

## Design (impeccable, Operate mode)

Use scene: the pill floats over any app, light or dark; the settings window is visited rarely and should feel native to Windows 11. Settings follow the system theme (`prefers-color-scheme`). Font: `"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif` everywhere; sizes 12 / 13 / 15 / 18 px; weights 400 / 600. One accent, coral, only for "live" (listening bars, primary button, progress, focus ring).

Tokens (CSS custom properties in `src/shared/tokens.css`):

| token | light | dark |
|---|---|---|
| `--bg` | `oklch(0.985 0.003 60)` | `oklch(0.19 0.006 60)` |
| `--panel` | `oklch(0.96 0.004 60)` | `oklch(0.23 0.007 60)` |
| `--text` | `oklch(0.22 0.01 60)` | `oklch(0.94 0.005 60)` |
| `--muted` | `oklch(0.48 0.01 60)` | `oklch(0.70 0.01 60)` |
| `--line` | `oklch(0.90 0.005 60)` | `oklch(0.30 0.008 60)` |
| `--accent` | `oklch(0.55 0.17 35)` | `oklch(0.72 0.16 35)` |
| `--on-accent` | `oklch(0.99 0 0)` | `oklch(0.18 0.01 35)` |
| `--danger` | `oklch(0.52 0.18 25)` | `oklch(0.72 0.16 25)` |

Pill (always dark, no theme switch): ink `oklch(0.22 0.01 60 / 0.94)`, text `oklch(0.96 0.005 60)`, live `oklch(0.72 0.17 35)`, ok `oklch(0.78 0.14 150)`, error `oklch(0.72 0.17 25)`, neutral bars `oklch(0.75 0.01 60)`. Height 44 px, radius 999 px, padding `0 16px 0 12px`, gap 10 px, 13 px / 500 text. Elevation: `box-shadow: 0 6px 20px oklch(0 0 0 / 0.28), 0 1px 2px oklch(0 0 0 / 0.3)` plus a `1px` inset ring `oklch(1 0 0 / 0.10)` so it separates from dark desktops. The pill sits bottom-centre of its 360×140 transparent window, 8 px from the bottom.

- listening: five bars, 3 px wide, 3 px gap, radius 2 px, colour live; height `4 + 16 * min(1, level * 8)` px times `[0.55, 0.8, 1, 0.8, 0.55]`; `transition: height 80ms linear`. Label "Listening".
- thinking: bars at 6 px, neutral colour, opacity wave 0.35↔1 over 900 ms, each bar delayed 120 ms. Label "Thinking". Reduced motion: static at 0.6.
- done: 16 px check icon (inline SVG, stroke 1.75, ok colour). Label "Typed".
- message: 16 px info icon (error colour when `tone: "error"`), the text, max 300 px, one line, ellipsis.
- copy: card, width 340 px, radius 14 px, padding 12 px 14 px. Title 13/600 from reason — focusMoved "You switched windows, so it wasn't typed", elevated "That window is running as admin, so Saysee can't type into it", failed "Saysee couldn't type into that window". Body: the text, 13/400, two lines then ellipsis. Row: Copy button (accent `oklch(0.72 0.17 35)`, text `oklch(0.18 0.01 35)`, height 28, radius 6, padding 0 12px, 13/600) and a 28 px dismiss icon button (X, stroke 1.75). After Copy the button reads "Copied" for 600 ms, then `dismiss_pill`.
- Motion: enter opacity 0→1 and `translateY(6px)`→0 over 160 ms `cubic-bezier(0.16, 1, 0.3, 1)`; state changes cross-fade 120 ms; reduced motion removes translate.

Settings window: single column, max-width 520 px, padding 24 px, `--bg` background. Header "Saysee" 18/600 with a muted 13 px line under it: "Hold Right Ctrl and speak. Let go to type." (text follows the chosen key and mode; toggle: "Press Right Ctrl to start, press again to type."). Sections separated by 1 px `--line` rules, 28 px above each section heading (13/600), 10 px below. No cards.

1. **Shortcut** — key `<select>` (Right Ctrl, Right Alt, Right Shift, Scroll Lock); mode as a two-option segmented control ("Hold to talk" / "Press to start and stop"), 32 px tall, selected segment `--panel` with 600 weight.
2. **Microphone** — `<select>`: "System default" (value `""`) then devices.
3. **Speech model** — two radio rows: "Small" + muted "More accurate · 190 MB"; "Base" + muted "Faster on older PCs · 60 MB". Right side of each row: "Installed" (muted), or a "Download" secondary button, or while downloading a 4 px `--accent` progress bar (track `--line`, 120 px wide), "42%" in tabular numerals and a "Cancel" text button. Failure: `--danger` 12 px message under the row. Choosing a model that is not installed starts its download.
4. **Typing** — label "Apps that need typed text instead of paste", list of process names as rows (name + remove icon button), input (placeholder "WindowsTerminal.exe") + "Add" button; help 12 px muted "Use the program's file name. Saysee types into these apps key by key."

Controls: height 32 px, radius 6 px, 1 px `--line` border, `--bg` fill; hover border `--muted`; focus `outline: 2px solid var(--accent); outline-offset: 2px`; disabled opacity 0.5. Primary button `--accent` / `--on-accent`; secondary button `--panel` fill with `--line` border. `::selection` `--accent` at 25%. Every change saves immediately through `save_settings`; no Save button.
