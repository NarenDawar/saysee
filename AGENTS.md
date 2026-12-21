# Saysee — notes for implementers

Local push-to-talk dictation for Windows. Tauri 2 + Rust backend
(`src-tauri/src`), React + TypeScript frontend (`src/`), pnpm.

## Rules

- Privacy: audio, screen text, transcripts and keystrokes stay in memory.
  Never write them to disk and never log them (not even in debug logs).
  Log only errors, with `crate::log_error!` / `crate::log_warn!`.
- No network access except the pinned model downloads.
- Windows-only code goes behind `#[cfg(windows)]`; pure logic goes in
  separate, platform-independent functions with unit tests.
- No new dependencies unless the task says so. Do not edit `Cargo.toml`,
  `package.json`, lockfiles or `tauri.conf.json` unless the task says so.
- Errors shown to the user are plain sentences starting "Saysee ...".
- Rust: edition 2024, `cargo clippy` clean, no `unwrap()` outside tests
  (use `unwrap_or_else(|e| e.into_inner())` for poisoned mutexes).
- Never read or run anything outside this folder.

## Checks

- Rust: `cd src-tauri; cargo test` (and `cargo clippy --all-targets`).
- Frontend: `pnpm typecheck; pnpm test`.
