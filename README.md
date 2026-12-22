# Saysee

Free, open-source, fully local push-to-talk dictation for Windows that **reads the screen it's typing into**.

Hold a key, speak, and clean text appears in the focused app. Saysee reads the focused window's text with Windows UI Automation and uses the names, jargon and code identifiers it finds, so "tell Priyanka the get user by id call fails" comes out as "Tell Priyanka the `getUserById` call fails". Nothing leaves your PC.

**Status:** in development, no installer yet. Dictation works, and on-screen names and identifiers are given to the speech model as hints. Turning a spoken "get user by id" into the exact on-screen spelling every time is the next milestone. See [the design](docs/superpowers/specs/2026-12-21-saysee-design.md).

**Privacy:** screen text, audio and transcripts stay in memory and are never saved. Password fields, windows running as admin and any app on your never-read list are not read. Screen reading can be turned off in Settings, where you can also see the words it picked up last time.

License: MIT. Third-party notices are in [THIRD_PARTY.md](THIRD_PARTY.md).
