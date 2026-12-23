<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/wordmark-dark.svg">
    <img src="docs/assets/wordmark-light.svg" alt="Saysee" width="360">
  </picture>
</p>

<p align="center">
  <b>Free, open source dictation for Windows that reads the screen you're typing into.</b><br>
  Hold a key, speak, let go. Whisper runs on your own PC, so your voice never leaves it.
</p>

<p align="center">
  <a href="https://github.com/NarenDawar/saysee/releases/tag/v0.1.0-alpha.1">Download</a> ·
  <a href="https://narendawar.github.io/saysee/">Website</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#questions">Questions</a>
</p>

> [!NOTE]
> Saysee is an early test build. Expect rough edges, and please
> [report what breaks](https://github.com/NarenDawar/saysee/issues).

Speech-to-text is good at ordinary English and bad at the words on your screen: a colleague's
name, a product, a function called `getUserById`. Saysee looks at the window you're dictating
into, picks out those unusual words, and gives them to the speech model as hints.

| On your screen | You say | Saysee aims to type |
| --- | --- | --- |
| `const user = await getUserById(id)` | "the get user by id call fails" | The `getUserById` call fails. |

Today those hints make the right spelling more likely, not certain. A correction step that
matches what you said against the words on screen is the next milestone.

## What works today

- **Push-to-talk anywhere.** Hold Right Ctrl and speak, or switch to press-to-start and
  press-to-stop. Right Alt, Right Shift and Scroll Lock work too.
- **Screen reading.** Names, jargon and code identifiers from the focused window become
  hints for Whisper. Settings shows the words it picked up last time.
- **Offline speech-to-text.** [whisper.cpp](https://github.com/ggml-org/whisper.cpp) runs on
  your processor. No graphics card needed.
- **Two speech models.** Small (190 MB, more accurate) or Base (60 MB, for older PCs).
- **Safe pasting.** If you switch windows while talking, Saysee shows the text with a Copy
  button instead of typing it in the wrong place. Copied text is put back on your clipboard
  afterwards.

On the development laptop, using the processor only, a 4-second clip takes about 1.3 seconds
to transcribe and a 10-second clip about 3 seconds.

## Install

1. Download `Saysee-Setup-x64.exe` from [the test release](https://github.com/NarenDawar/saysee/releases/tag/v0.1.0-alpha.1) and run it. It doesn't
   need admin rights.
2. The installer isn't code signed yet, so Windows may warn you. Choose **More info**, then
   **Run anyway**.
3. On first run, Saysee downloads a 190 MB speech model. After that it works offline.
4. Click into any text box, hold **Right Ctrl**, speak, and let go.

You need 64-bit Windows 10 or 11 and a processor with AVX2, which most PCs made since 2015 have.

## How it works

1. When you press the key, Saysee starts recording and spends up to 150 ms reading the
   focused window through Windows UI Automation, the interface screen readers use. It takes
   no screenshots.
2. It ranks the unusual words it found and passes up to 40 of them to Whisper as a glossary.
3. When you let go, Whisper transcribes the clip and Saysee pastes the text where your cursor was.

## Privacy

- Audio, screen text and transcripts stay in memory. They are never saved or logged.
- The only network request is the speech model download, from Hugging Face, checked against
  a known SHA-256 hash. There is no account and no telemetry.
- Password fields, windows running as administrator and apps on your never-read list are
  not read. 1Password, Bitwarden, KeePass and KeePassXC are on that list from the start.
- You can turn screen reading off and use Saysee as plain dictation.

## Build from source

You need 64-bit Windows 10 or 11, [Rust](https://rustup.rs), [Node.js](https://nodejs.org)
with [pnpm](https://pnpm.io), the Visual Studio C++ Build Tools,
[CMake](https://cmake.org) and [LLVM](https://releases.llvm.org).

```powershell
git clone https://github.com/NarenDawar/saysee.git
cd saysee
pnpm install
pnpm tauri build
```

The first build compiles whisper.cpp and can take ten minutes or more. The app is
`src-tauri\target\release\saysee.exe`. Choose a speech model in Settings the first time you run it.

Run the tests with `pnpm test`, and `cargo test` inside `src-tauri`.

## Questions

**Is Saysee an alternative to Wispr Flow?**
It aims to be a free, local one for Windows. It is much earlier: English only, a test
build, and no AI rewriting of what you said.

**How is it different from Windows voice typing (Win + H)?**
On most PCs, Windows voice typing sends your voice to Microsoft's online speech service. Saysee
transcribes on your PC and uses the text in the focused window as hints.

**Does it work offline?**
Yes, once the speech model has downloaded.

**Does it work in VS Code, Slack, Gmail or Word?**
Saysee pastes into the focused app, so most apps should work. How much it can read depends
on what each app exposes to Windows. Where it can read nothing, you get ordinary dictation.
If an app gives you trouble, please [open an issue](https://github.com/NarenDawar/saysee/issues).

**Is there a Mac or Linux version?**
No. [Handy](https://github.com/cjpais/Handy) is a good open source dictation app for all
three systems, with installers available now.

## Roadmap

- [x] Push-to-talk dictation
- [x] Screen reading
- [ ] Correction against on-screen words, with a published accuracy benchmark
- [ ] Styles for code, chat and email, with optional local cleanup
- [x] Windows installer (test build, not code signed)

The full plan is in [the design](docs/superpowers/specs/2026-12-21-saysee-design.md).

## License

[MIT](LICENSE). Third-party notices are in [THIRD_PARTY.md](THIRD_PARTY.md).
