#[cfg(windows)]
fn main() {
    use std::thread;
    use std::time::Duration;

    use saysee_lib::context::uia;
    use saysee_lib::context::{Snippet, Source};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    println!("Focus a window; reading in 3 seconds");
    thread::sleep(Duration::from_secs(3));

    for round in 1..=2 {
        if round > 1 {
            thread::sleep(Duration::from_millis(400));
        }
        // SAFETY: GetForegroundWindow takes no arguments and has no preconditions.
        let foreground = unsafe { GetForegroundWindow().0 as isize };
        let read = uia::read(foreground, Duration::from_millis(150));
        let count = |wanted: fn(&Snippet) -> bool| {
            read.snippets.iter().filter(|snippet| wanted(snippet)).count()
        };
        let focused = count(|snippet| matches!(snippet.source, Source::Focused { .. }));
        let title = count(|snippet| matches!(snippet.source, Source::Title));
        let window = count(|snippet| matches!(snippet.source, Source::Window));
        let chars: usize = read
            .snippets
            .iter()
            .map(|snippet| snippet.text.chars().count())
            .sum();
        let has_focus = read.focus.is_some();
        let is_edit = read.focus.as_ref().is_some_and(|focus| focus.is_edit);
        println!(
            "read {round}: status={:?} elapsed_ms={} focused={focused} title={title} window={window} chars={chars} focus={has_focus} is_edit={is_edit}",
            read.status, read.elapsed_ms
        );
    }
}

#[cfg(not(windows))]
fn main() {}
