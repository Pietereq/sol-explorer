//! Explorer-style grouping of a folder's entries ("Grupuj według").
use crate::entry::Entry;
use crate::viewmode::GroupBy;
use std::collections::HashSet;
use std::time::SystemTime;

/// One line of a grouped list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// Group header; `count` is the number of entries in the group (also when collapsed).
    Header { label: String, count: usize, collapsed: bool },
    /// Position in `visible` (so `FolderView::entry(pos)` finds it).
    Item(usize),
}

/// Date buckets, newest first, worded like Windows Explorer: Polish and English.
pub const DATE_BUCKETS: [(&str, &str); 8] = [
    ("Dzisiaj", "Today"),
    ("Wczoraj", "Yesterday"),
    ("Wcześniej w tym tygodniu", "Earlier this week"),
    ("W ubiegłym tygodniu", "Last week"),
    ("Wcześniej w tym miesiącu", "Earlier this month"),
    ("W ubiegłym miesiącu", "Last month"),
    ("Wcześniej w tym roku", "Earlier this year"),
    ("Dawno temu", "A long time ago"),
];

/// Header of the folders group when grouping by type.
pub fn folders_label() -> &'static str {
    crate::tr("Foldery", "Folders")
}

/// Type label shown in the "Typ" column and used for grouping by type.
pub fn kind_label(e: &Entry) -> String {
    if e.is_dir() {
        crate::tr("Folder plików", "File folder").into()
    } else if e.ext.is_empty() {
        crate::tr("Plik", "File").into()
    } else {
        crate::trf!("Plik {}", "{} file", e.ext.to_uppercase())
    }
}

/// (year, month 1..=12, day) of a day number counted from 1970-01-01 (H. Hinnant's algorithm).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Local day number of `t` with the given UTC offset in seconds.
pub(crate) fn local_day(t: SystemTime, utc_offset_secs: i32) -> i64 {
    let secs = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64) - 1,
    };
    (secs + utc_offset_secs as i64).div_euclid(86_400)
}

/// Index into `DATE_BUCKETS` for a modification time. Weeks start on Monday;
/// a missing time and anything older than this year is "Dawno temu"; future times count as today.
pub fn date_bucket(modified: Option<SystemTime>, now: SystemTime, utc_offset_secs: i32) -> usize {
    let Some(m) = modified else { return 7 };
    let today = local_day(now, utc_offset_secs);
    let day = local_day(m, utc_offset_secs);
    if day >= today {
        return 0;
    }
    if day == today - 1 {
        return 1;
    }
    // 1970-01-01 was a Thursday: Monday-based weekday = (d + 3) mod 7.
    let week_start = today - (today + 3).rem_euclid(7);
    if day >= week_start {
        return 2;
    }
    if day >= week_start - 7 {
        return 3;
    }
    let (ty, tm, _) = civil(today);
    let (y, m, _) = civil(day);
    if (y, m) == (ty, tm) {
        return 4;
    }
    let (py, pm) = if tm == 1 { (ty - 1, 12) } else { (ty, tm - 1) };
    if (y, m) == (py, pm) {
        return 5;
    }
    if y == ty {
        return 6;
    }
    7
}

/// Group `visible` (indices into `entries`, already sorted) into header + item rows.
/// Order inside a group follows `visible`. Date groups go newest first; type groups put
/// "Foldery" first, then type labels alphabetically. Empty groups are left out, and the
/// items of a group whose label is in `collapsed` are left out (its header stays).
/// `GroupBy::None` gives one item row per visible entry and no headers.
pub fn group_rows(
    entries: &[Entry],
    visible: &[usize],
    group: GroupBy,
    now: SystemTime,
    utc_offset_secs: i32,
    collapsed: &HashSet<String>,
) -> Vec<Row> {
    // (label, positions) in display order of the groups.
    let groups: Vec<(String, Vec<usize>)> = match group {
        GroupBy::None => return (0..visible.len()).map(Row::Item).collect(),
        GroupBy::Modified => {
            let mut b: Vec<Vec<usize>> = vec![Vec::new(); DATE_BUCKETS.len()];
            for (pos, &i) in visible.iter().enumerate() {
                let Some(e) = entries.get(i) else { continue };
                b[date_bucket(e.modified, now, utc_offset_secs)].push(pos);
            }
            DATE_BUCKETS.iter().map(|&(pl, en)| crate::tr(pl, en).to_string()).zip(b).collect()
        }
        GroupBy::Kind => {
            let mut folders = Vec::new();
            let mut by: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
            for (pos, &i) in visible.iter().enumerate() {
                let Some(e) = entries.get(i) else { continue };
                if e.is_dir() {
                    folders.push(pos);
                } else {
                    by.entry(kind_label(e)).or_default().push(pos);
                }
            }
            let mut v = vec![(folders_label().to_string(), folders)];
            let mut rest: Vec<(String, Vec<usize>)> = by.into_iter().collect();
            rest.sort_by(|a, b| crate::natural_cmp(&a.0, &b.0));
            v.extend(rest);
            v
        }
    };
    let mut rows = Vec::with_capacity(visible.len() + groups.len());
    for (label, items) in groups {
        if items.is_empty() {
            continue;
        }
        let is_collapsed = collapsed.contains(&label);
        rows.push(Row::Header { label, count: items.len(), collapsed: is_collapsed });
        if !is_collapsed {
            rows.extend(items.into_iter().map(Row::Item));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryKind;
    use crate::sort::tests::e;
    use std::time::Duration;

    const DAY: u64 = 86_400;
    /// 2026-12-17 (a Thursday) 10:00 UTC.
    fn now() -> SystemTime {
        // days from 1970-01-01 to 2026-12-17
        SystemTime::UNIX_EPOCH + Duration::from_secs(20_804 * DAY + 10 * 3600)
    }
    fn at(days_ago: u64, hours: u64) -> Option<SystemTime> {
        Some(now() - Duration::from_secs(days_ago * DAY) + Duration::from_secs(hours * 3600) - Duration::from_secs(10 * 3600))
    }
    fn label(b: usize) -> &'static str {
        DATE_BUCKETS[b].0
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_804), (2026, 12, 17));
        assert_eq!(civil(-1), (1969, 12, 31));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn date_buckets_like_windows() {
        let n = now();
        assert_eq!(label(date_bucket(at(0, 1), n, 0)), "Dzisiaj");
        assert_eq!(label(date_bucket(at(0, 23), n, 0)), "Dzisiaj", "later today");
        assert_eq!(label(date_bucket(at(1, 12), n, 0)), "Wczoraj");
        // Thursday: Monday 14th is earlier this week, Tuesday too.
        assert_eq!(label(date_bucket(at(3, 12), n, 0)), "Wcześniej w tym tygodniu");
        assert_eq!(label(date_bucket(at(2, 12), n, 0)), "Wcześniej w tym tygodniu");
        // Sunday 13th and Monday 7th: last week.
        assert_eq!(label(date_bucket(at(4, 12), n, 0)), "W ubiegłym tygodniu");
        assert_eq!(label(date_bucket(at(10, 12), n, 0)), "W ubiegłym tygodniu");
        // Sunday 6th: earlier this month.
        assert_eq!(label(date_bucket(at(11, 12), n, 0)), "Wcześniej w tym miesiącu");
        assert_eq!(label(date_bucket(at(16, 12), n, 0)), "Wcześniej w tym miesiącu"); // Dec 1
        assert_eq!(label(date_bucket(at(17, 12), n, 0)), "W ubiegłym miesiącu"); // Nov 30
        assert_eq!(label(date_bucket(at(46, 12), n, 0)), "W ubiegłym miesiącu"); // Nov 1
        assert_eq!(label(date_bucket(at(47, 12), n, 0)), "Wcześniej w tym roku"); // Oct 31
        assert_eq!(label(date_bucket(at(350, 12), n, 0)), "Wcześniej w tym roku"); // Jan 1
        assert_eq!(label(date_bucket(at(351, 12), n, 0)), "Dawno temu"); // Dec 31, 2025
        assert_eq!(label(date_bucket(None, n, 0)), "Dawno temu");
        assert_eq!(label(date_bucket(at(0, 48), n, 0)), "Dzisiaj", "future counts as today");
    }

    #[test]
    fn earlier_rules_win_when_ranges_overlap() {
        // Monday 2026-12-07: yesterday (Sunday) is also last week → "Wczoraj".
        let mon = SystemTime::UNIX_EPOCH + Duration::from_secs(20_794 * DAY + 9 * 3600);
        let sun = mon - Duration::from_secs(DAY);
        assert_eq!(label(date_bucket(Some(sun), mon, 0)), "Wczoraj");
        // Tuesday 2026-12-01: last week's Wednesday is November, but still "W ubiegłym tygodniu".
        let tue = SystemTime::UNIX_EPOCH + Duration::from_secs(20_788 * DAY + 9 * 3600);
        let wed = tue - Duration::from_secs(6 * DAY);
        assert_eq!(label(date_bucket(Some(wed), tue, 0)), "W ubiegłym tygodniu");
        // January: last month is December of the previous year.
        let jan = SystemTime::UNIX_EPOCH + Duration::from_secs(20_834 * DAY + 9 * 3600); // 2027-01-16
        let dec = SystemTime::UNIX_EPOCH + Duration::from_secs(20_800 * DAY); // 2026-12-13
        assert_eq!(label(date_bucket(Some(dec), jan, 0)), "W ubiegłym miesiącu");
    }

    #[test]
    fn utc_offset_moves_the_day_boundary() {
        // now = 10:00 UTC. A file from 23:30 UTC the day before is "Wczoraj" in UTC,
        // but "Dzisiaj" at UTC+1 (00:30 local).
        let n = now();
        let m = n - Duration::from_secs(10 * 3600 + 1800);
        assert_eq!(label(date_bucket(Some(m), n, 0)), "Wczoraj");
        assert_eq!(label(date_bucket(Some(m), n, 3600)), "Dzisiaj");
    }

    fn dated(name: &str, days_ago: u64) -> Entry {
        let mut x = e(name, EntryKind::File, 0);
        x.modified = at(days_ago, 12);
        x
    }

    #[test]
    fn group_by_date_keeps_sort_order_and_skips_empty_groups() {
        let all = vec![dated("a", 0), dated("b", 400), dated("c", 0), dated("d", 1)];
        let visible = vec![3, 2, 1, 0]; // d, c, b, a
        let rows = group_rows(&all, &visible, GroupBy::Modified, now(), 0, &HashSet::new());
        let h = |l: &str, c| Row::Header { label: l.into(), count: c, collapsed: false };
        assert_eq!(
            rows,
            vec![h("Dzisiaj", 2), Row::Item(1), Row::Item(3), h("Wczoraj", 1), Row::Item(0), h("Dawno temu", 1), Row::Item(2)]
        );
    }

    #[test]
    fn group_by_kind_folders_first_then_alphabetical() {
        let all = vec![
            e("z.png", EntryKind::File, 0),
            e("dir", EntryKind::Dir, 0),
            e("a.txt", EntryKind::File, 0),
            e("b.png", EntryKind::File, 0),
            e("Makefile", EntryKind::File, 0),
        ];
        let visible = vec![0, 1, 2, 3, 4];
        let rows = group_rows(&all, &visible, GroupBy::Kind, now(), 0, &HashSet::new());
        let labels: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Header { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, vec!["Foldery", "Plik", "Plik PNG", "Plik TXT"]);
        // PNG group keeps visible order: z.png (pos 0) before b.png (pos 3)
        let png = rows.iter().position(|r| matches!(r, Row::Header { label, .. } if label == "Plik PNG")).unwrap();
        assert_eq!(&rows[png + 1..png + 3], &[Row::Item(0), Row::Item(3)]);
    }

    #[test]
    fn collapsed_groups_keep_header_and_count_but_hide_items() {
        let all = vec![dated("a", 0), dated("b", 0), dated("c", 1)];
        let collapsed: HashSet<String> = ["Dzisiaj".to_string()].into();
        let rows = group_rows(&all, &[0, 1, 2], GroupBy::Modified, now(), 0, &collapsed);
        assert_eq!(
            rows,
            vec![
                Row::Header { label: "Dzisiaj".into(), count: 2, collapsed: true },
                Row::Header { label: "Wczoraj".into(), count: 1, collapsed: false },
                Row::Item(2),
            ]
        );
    }

    #[test]
    fn no_grouping_is_one_item_per_visible_entry() {
        let all = vec![dated("a", 0), dated("b", 3)];
        let rows = group_rows(&all, &[1, 0], GroupBy::None, now(), 0, &HashSet::new());
        assert_eq!(rows, vec![Row::Item(0), Row::Item(1)]);
    }

    #[test]
    fn kind_labels() {
        assert_eq!(kind_label(&e("x", EntryKind::Dir, 0)), "Folder plików");
        assert_eq!(kind_label(&e("x.Png", EntryKind::File, 0)), "Plik PNG");
        assert_eq!(kind_label(&e("Makefile", EntryKind::File, 0)), "Plik");
    }
}
