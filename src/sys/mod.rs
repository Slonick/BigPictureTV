pub mod audio;
pub mod desktop;
pub mod display;
pub mod hdr;
pub mod http;
pub mod input;
pub mod media;
pub mod network;
pub mod night_light;
pub mod power;
pub mod process;
pub mod registry;
pub mod secret;
pub mod shell;
pub mod signature;
pub mod tls;
pub mod window;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}
