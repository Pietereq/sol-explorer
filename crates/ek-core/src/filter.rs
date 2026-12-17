//! Quick filter of the visible list.
use crate::entry::Entry;

/// Indices into `all` whose names match `query`: case-insensitive substring,
/// or a whole-name wildcard match when the query contains `*` or `?`.
/// An empty (or whitespace-only) query matches everything.
pub fn filter_entries<'a>(all: &'a [Entry], query: &str) -> Vec<usize> {
    let q = query.trim();
    if q.is_empty() {
        return (0..all.len()).collect();
    }
    let q = q.to_lowercase();
    let pattern: Vec<char> = q.chars().collect();
    let wild = pattern.iter().any(|c| matches!(c, '*' | '?'));
    all.iter()
        .enumerate()
        .filter(|(_, e)| {
            let name = e.name.to_lowercase();
            if wild {
                let n: Vec<char> = name.chars().collect();
                wildcard_match(&pattern, &n)
            } else {
                name.contains(q.as_str())
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// `*` = any run of chars (incl. empty), `?` = exactly one char. Linear-ish
/// greedy matcher with single backtrack point (no recursion blow-up).
fn wildcard_match(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, si));
            pi += 1;
        } else if let Some((sp, ss)) = star {
            pi = sp + 1;
            si = ss + 1;
            star = Some((sp, ss + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use crate::sort::tests::e;

    fn run(names: &[&str], q: &str) -> Vec<String> {
        let v: Vec<Entry> = names.iter().map(|n| e(n, EntryKind::File, 0)).collect();
        filter_entries(&v, q).into_iter().map(|i| v[i].name.to_string()).collect()
    }

    #[test]
    fn filter_wildcards() {
        let all = ["main.rs", "rs.txt", "lib.RS", "Cargo.toml"];
        assert_eq!(run(&all, "*.rs"), ["main.rs", "lib.RS"]);
        assert_eq!(run(&all, "?ib.*"), ["lib.RS"]);
        assert_eq!(run(&all, "*a*"), ["main.rs", "Cargo.toml"]);
    }

    #[test]
    fn filter_substring_case_insensitive() {
        let all = ["Zdjęcie.JPG", "notatki.txt", "ZDJĘCIA"];
        assert_eq!(run(&all, "zdję"), ["Zdjęcie.JPG", "ZDJĘCIA"]);
        assert_eq!(run(&all, ""), all);
        assert_eq!(run(&all, "brak"), Vec::<String>::new());
    }
}
