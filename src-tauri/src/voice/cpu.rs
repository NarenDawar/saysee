//! Checks that the processor can run the speech engine. whisper.cpp is built
//! with AVX2 and friends (see `.cargo/config.toml`), and running it without
//! them would crash the app instead of failing with a message.

pub const MSG_UNSUPPORTED: &str =
    "Saysee can't run speech recognition on this processor. It needs AVX2, which most PCs made since 2015 have.";

pub fn check() -> Result<(), String> {
    if supported() {
        Ok(())
    } else {
        Err(MSG_UNSUPPORTED.to_string())
    }
}

#[cfg(target_arch = "x86_64")]
fn supported() -> bool {
    std::is_x86_feature_detected!("sse4.2")
        && std::is_x86_feature_detected!("avx2")
        && std::is_x86_feature_detected!("fma")
        && std::is_x86_feature_detected!("f16c")
        && std::is_x86_feature_detected!("bmi2")
}

#[cfg(not(target_arch = "x86_64"))]
fn supported() -> bool {
    true
}
