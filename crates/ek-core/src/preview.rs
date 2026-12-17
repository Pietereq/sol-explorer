//! Text for the preview pane: which files get a text preview, and how the
//! first bytes of a file are turned into something safe to show.

/// Most bytes read from a file for its preview.
pub const MAX_BYTES: usize = 32 * 1024;
/// Most lines shown.
pub const MAX_LINES: usize = 400;

const TEXT_EXTS: &[&str] = &[
    "txt", "md", "log", "ini", "cfg", "conf", "toml", "json", "jsonc", "yaml", "yml", "xml", "csv", "tsv", "html", "htm", "css",
    "js", "mjs", "ts", "tsx", "jsx", "rs", "py", "c", "h", "cpp", "hpp", "cs", "java", "kt", "go", "lua", "luau", "sh", "bat",
    "cmd", "ps1", "reg", "sql", "gitignore", "env", "nfo", "srt", "rc",
];

/// Whether files with this (lowercase, dotless) extension get a text preview.
pub fn is_text_ext(ext: &str) -> bool {
    TEXT_EXTS.contains(&ext)
}

/// Turn the first bytes of a file into preview text, or `None` for binary data.
/// Invalid UTF-8 is replaced, a UTF-8 BOM dropped, and long text cut to
/// [`MAX_LINES`] lines with a trailing "…" line.
pub fn text_preview(bytes: &[u8]) -> Option<String> {
    let bytes = &bytes[..bytes.len().min(MAX_BYTES)];
    if bytes.contains(&0) {
        return None;
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines();
    let mut out: Vec<&str> = lines.by_ref().take(MAX_LINES).collect();
    if lines.next().is_some() {
        out.push("…");
    }
    Some(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_text_types_are_previewable() {
        for e in ["txt", "md", "rs", "json", "log", "ps1"] {
            assert!(is_text_ext(e), "{e}");
        }
        for e in ["exe", "png", "zip", "", "docx"] {
            assert!(!is_text_ext(e), "{e}");
        }
    }

    #[test]
    fn plain_text_passes_through_without_bom() {
        assert_eq!(text_preview(b"\xEF\xBB\xBFzazolc gesla\njazn").as_deref(), Some("zazolc gesla\njazn"));
        assert_eq!(text_preview("Zażółć".as_bytes()).as_deref(), Some("Zażółć"));
    }

    #[test]
    fn binary_is_rejected() {
        assert_eq!(text_preview(b"MZ\x90\x00\x03\x00"), None);
    }

    #[test]
    fn invalid_utf8_is_replaced_not_rejected() {
        let t = text_preview(b"ab\xFFcd").unwrap();
        assert!(t.starts_with("ab") && t.ends_with("cd"));
    }

    #[test]
    fn long_text_is_cut_to_max_lines() {
        let many = "x\n".repeat(MAX_LINES + 50);
        let t = text_preview(many.as_bytes()).unwrap();
        assert_eq!(t.lines().count(), MAX_LINES + 1);
        assert_eq!(t.lines().last(), Some("…"));
    }

    #[test]
    fn empty_file_previews_as_empty_text() {
        assert_eq!(text_preview(b"").as_deref(), Some(""));
    }
}
