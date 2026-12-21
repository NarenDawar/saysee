//! Minimal logging: error and warning lines to stderr. Never log audio,
//! screen text, transcripts or keystrokes.

/// `eprintln!` with an `error:` prefix.
#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { eprintln!("error: {}", format!($($arg)*)) };
}

/// `eprintln!` with a `warn:` prefix.
#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { eprintln!("warn: {}", format!($($arg)*)) };
}
