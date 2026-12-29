//! Human-readable formatting shown in the UI (Polish conventions, or English ones).
use crate::sizes::SizeState;

/// Binary units, 3 significant digits, decimal comma: `1,23 MB`, `12,3 GB`, `512 B`.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    let mut decimals = if v < 10.0 { 2 } else if v < 100.0 { 1 } else { 0 };
    // Rounding may push the value to the next unit (e.g. 1023.95 KB -> "1024 KB").
    let rounded = (v * 10f64.powi(decimals)).round() / 10f64.powi(decimals);
    if rounded >= 1024.0 && u < UNITS.len() - 1 {
        v = rounded / 1024.0;
        u += 1;
        decimals = 2;
    } else if rounded >= 100.0 {
        decimals = 0;
    } else if rounded >= 10.0 {
        decimals = decimals.min(1);
    }
    let text = format!("{:.*} {}", decimals as usize, v, UNITS[u]);
    if crate::i18n::english() { text } else { text.replace('.', ",") }
}

/// `strftime` pattern for a file's date and time.
pub fn date_format() -> &'static str {
    crate::tr("%d.%m.%Y %H:%M", "%Y-%m-%d %H:%M")
}

/// Text for the size column of a folder.
pub fn size_state_text(s: SizeState) -> String {
    match s {
        SizeState::Pending => String::new(),
        SizeState::Computing { so_far: 0 } => crate::tr("liczenie…", "calculating…").into(),
        SizeState::Computing { so_far } => format!("{}…", format_size(so_far)),
        SizeState::Done(n) => format_size(n),
        SizeState::Partial(n) => format!("≥ {}", format_size(n)),
        SizeState::Skipped => crate::tr("kliknij, by policzyć", "click to calculate").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_three_significant_digits() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1,00 KB");
        assert_eq!(format_size(1536), "1,50 KB");
        assert_eq!(format_size(12 * 1024 * 1024 + 300 * 1024), "12,3 MB");
        assert_eq!(format_size(500 * 1024 * 1024), "500 MB");
        assert_eq!(format_size(2 * 1024 * 1024 * 1024), "2,00 GB");
        assert_eq!(format_size(3 * 1024u64.pow(4)), "3,00 TB");
    }

    #[test]
    fn rounding_never_shows_1024() {
        // 1023.9 KB must not print "1024 KB"
        assert_eq!(format_size(1024 * 1024 - 100), "1,00 MB");
    }

    #[test]
    fn size_states() {
        assert_eq!(size_state_text(SizeState::Pending), "");
        assert_eq!(size_state_text(SizeState::Computing { so_far: 0 }), "liczenie…");
        assert_eq!(size_state_text(SizeState::Computing { so_far: 2048 }), "2,00 KB…");
        assert_eq!(size_state_text(SizeState::Done(1536)), "1,50 KB");
        assert_eq!(size_state_text(SizeState::Partial(1536)), "≥ 1,50 KB");
        assert_eq!(size_state_text(SizeState::Skipped), "kliknij, by policzyć");
    }
}
