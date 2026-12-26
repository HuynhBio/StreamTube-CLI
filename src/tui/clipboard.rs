//! Cross-platform clipboard helper supporting local OS clipboards (`arboard`)
//! and remote terminal sessions over SSH via OSC 52 escape sequences.
use base64::Engine;
use std::io::Write;

/// Copies `text` to the system clipboard and/or emits an OSC 52 terminal sequence
/// when running over SSH or when the native clipboard is unavailable.
///
/// Returns `true` if at least one clipboard transport succeeded.
pub fn copy_text(text: &str) -> bool {
    let mut ok = false;
    if let Ok(mut clipboard) = arboard::Clipboard::new()
        && clipboard.set_text(text.to_string()).is_ok()
    {
        ok = true;
    }

    let in_ssh = std::env::var_os("SSH_CONNECTION").is_some()
        || std::env::var_os("SSH_TTY").is_some()
        || std::env::var_os("SSH_CLIENT").is_some();

    if in_ssh || !ok {
        if write_osc52(text).is_ok() {
            ok = true;
        }
    }
    ok
}

/// Formats an OSC 52 clipboard write sequence (wrapping in DCS passthrough under tmux).
pub fn format_osc52(text: &str, in_tmux: bool) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    if in_tmux {
        format!("\x1bPtmux;\x1b\x1b]52;c;{encoded}\x07\x1b\\")
    } else {
        format!("\x1b]52;c;{encoded}\x07")
    }
}

fn write_osc52(text: &str) -> std::io::Result<()> {
    let in_tmux = std::env::var_os("TMUX").is_some();
    let seq = format_osc52(text, in_tmux);
    let mut stdout = std::io::stdout();
    stdout.write_all(seq.as_bytes())?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_standard_and_tmux_osc52_sequences() {
        let plain = format_osc52("hello", false);
        assert_eq!(plain, "\x1b]52;c;aGVsbG8=\x07");

        let tmux = format_osc52("hello", true);
        assert_eq!(tmux, "\x1bPtmux;\x1b\x1b]52;c;aGVsbG8=\x07\x1b\\");
    }
}

