//! Search query: words (all must be in the name, any case) and filters:
//! `ext:pdf,docx`, `size:>10mb`, `size:<500kb`, `data:dziś|tydzień|miesiąc|rok`
//! (or `dm:7d`), `typ:folder|plik`. Words may use `*` (any run) and `?` (one char).

use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindFilter {
    Folders,
    Files,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Lower-cased words, each a plain substring or a wildcard pattern.
    pub words: Vec<String>,
    pub exts: Vec<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    /// Modified within this long before "now".
    pub within: Option<Duration>,
    pub kind: Option<KindFilter>,
}

const DAY: u64 = 86_400;

fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.replace(',', ".").parse().ok()?;
    let mul = match unit.trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1024.0,
        "m" | "mb" => 1024.0 * 1024.0,
        "g" | "gb" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((n * mul) as u64)
}

fn parse_within(s: &str) -> Option<Duration> {
    let s = s.to_lowercase();
    let days = match s.as_str() {
        "dziś" | "dzis" | "dzisiaj" | "today" => 1,
        "tydzień" | "tydzien" | "week" => 7,
        "miesiąc" | "miesiac" | "month" => 31,
        "rok" | "year" => 366,
        _ => {
            let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
            let n: u64 = n.parse().ok()?;
            n * match unit {
                "d" | "" => 1,
                "w" | "t" => 7,
                "m" => 31,
                "y" | "r" => 366,
                _ => return None,
            }
        }
    };
    Some(Duration::from_secs(days * DAY))
}

impl Query {
    pub fn parse(text: &str) -> Query {
        let mut q = Query::default();
        for tok in text.split_whitespace() {
            let low = tok.to_lowercase();
            let filter = low.split_once(':').and_then(|(k, v)| {
                Some(match k {
                    "ext" | "rozszerzenie" => {
                        let exts: Vec<String> = v.split(',').map(|e| e.trim_start_matches('.').to_string()).filter(|e| !e.is_empty()).collect();
                        (!exts.is_empty()).then(|| q.exts.extend(exts))?
                    }
                    "size" | "rozmiar" => {
                        if let Some(n) = v.strip_prefix('>') {
                            q.min_size = Some(parse_size(n)?);
                        } else if let Some(n) = v.strip_prefix('<') {
                            q.max_size = Some(parse_size(n)?);
                        } else {
                            return None;
                        }
                    }
                    "data" | "dm" | "date" => q.within = Some(parse_within(v)?),
                    "typ" | "type" => {
                        q.kind = Some(match v {
                            "folder" | "folders" | "foldery" | "katalog" => KindFilter::Folders,
                            "plik" | "pliki" | "file" | "files" => KindFilter::Files,
                            _ => return None,
                        })
                    }
                    _ => return None,
                })
            });
            if filter.is_none() {
                q.words.push(low);
            }
        }
        q
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.exts.is_empty() && self.min_size.is_none() && self.max_size.is_none() && self.within.is_none() && self.kind.is_none()
    }

    /// Only the name decides (no size/date/kind filters): the index can answer alone.
    pub fn name_matches(&self, name: &str, is_dir: bool) -> bool {
        match self.kind {
            Some(KindFilter::Folders) if !is_dir => return false,
            Some(KindFilter::Files) if is_dir => return false,
            _ => {}
        }
        let lower;
        let name = if name.bytes().any(|b| b.is_ascii_uppercase() || b >= 0x80) {
            lower = name.to_lowercase();
            lower.as_str()
        } else {
            name
        };
        if !self.exts.is_empty() {
            let ext = match name.rfind('.') {
                Some(i) if i > 0 && !is_dir => &name[i + 1..],
                _ => return false,
            };
            if !self.exts.iter().any(|e| e == ext) {
                return false;
            }
        }
        self.words.iter().all(|w| if w.contains(['*', '?']) { wildcard(w, name) } else { name.contains(w.as_str()) })
    }

    pub fn matches(&self, name: &str, is_dir: bool, size: u64, modified: Option<SystemTime>, now: SystemTime) -> bool {
        if !self.name_matches(name, is_dir) {
            return false;
        }
        if (self.min_size.is_some() || self.max_size.is_some()) && is_dir {
            return false;
        }
        if self.min_size.is_some_and(|m| size <= m) || self.max_size.is_some_and(|m| size >= m) {
            return false;
        }
        if let Some(w) = self.within {
            match modified {
                Some(t) if now.duration_since(t).map_or(true, |age| age <= w) => {}
                _ => return false,
            }
        }
        true
    }
}

/// `*` = any run, `?` = one char; both sides already lower-cased.
fn wildcard(pat: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_filters_parse() {
        let q = Query::parse("Faktura  2024 ext:PDF,docx size:>1,5mb size:<2gb data:tydzień typ:plik");
        assert_eq!(q.words, ["faktura", "2024"]);
        assert_eq!(q.exts, ["pdf", "docx"]);
        assert_eq!(q.min_size, Some(1_572_864));
        assert_eq!(q.max_size, Some(2 * 1024 * 1024 * 1024));
        assert_eq!(q.within, Some(Duration::from_secs(7 * DAY)));
        assert_eq!(q.kind, Some(KindFilter::Files));
        assert_eq!(Query::parse("dm:3d").within, Some(Duration::from_secs(3 * DAY)));
        assert_eq!(Query::parse("typ:folder").kind, Some(KindFilter::Folders));
        assert_eq!(Query::parse("*.mp4").exts, Vec::<String>::new(), "a wildcard stays a word");
        assert!(Query::parse("   ").is_empty());
        assert_eq!(Query::parse("size:>abc").words, ["size:>abc"], "a broken filter is searched as text");
    }

    #[test]
    fn names_match_any_case_all_words_and_wildcards() {
        let q = Query::parse("rap 24");
        assert!(q.name_matches("Raport_2024.pdf", false));
        assert!(!q.name_matches("Raport.pdf", false));
        assert!(Query::parse("łódź").name_matches("Zdjęcia ŁÓDŹ", true));
        assert!(Query::parse("img_*.jpg").name_matches("IMG_0042.JPG", false));
        assert!(!Query::parse("img_*.jpg").name_matches("img_0042.jpg.bak", false), "a wildcard covers the whole name");
        assert!(Query::parse("ext:pdf").name_matches("a.PDF", false));
        assert!(!Query::parse("ext:pdf").name_matches("pdf", true), "folders have no extension");
        assert!(!Query::parse("typ:folder").name_matches("x", false));
    }

    #[test]
    fn size_and_date_filters() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100 * DAY);
        let q = Query::parse("size:>1mb dm:7d");
        assert!(q.matches("a", false, 2 << 20, Some(now - Duration::from_secs(DAY)), now));
        assert!(!q.matches("a", false, 2 << 20, Some(now - Duration::from_secs(9 * DAY)), now));
        assert!(!q.matches("a", false, 1000, Some(now), now));
        assert!(!q.matches("a", false, 2 << 20, None, now), "unknown date doesn't pass a date filter");
        assert!(!Query::parse("size:>1").matches("d", true, 0, Some(now), now), "size filters skip folders");
    }
}
