use crate::config::{DateFilter, ExtPreset, KindFilter, SortMode};
use crate::entry::FileEntry;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchToken {
    Contains(String),
    NotContains(String),
    Ext(String),
    NotExt(String),
}

impl MatchToken {
    fn has_extension(name_lower: &str, is_dir: bool, expected_ext: &str) -> bool {
        if is_dir {
            return false;
        }
        name_lower
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext == expected_ext)
    }

    pub fn matches(
        &self,
        name_lower: &str,
        path_lower: &str,
        is_dir: bool,
        search_in_path: bool,
    ) -> bool {
        match self {
            MatchToken::Contains(term) => {
                if term.contains('\\') || term.contains('/') {
                    let norm_term = term.replace('/', "\\");
                    path_lower.contains(&norm_term)
                } else if search_in_path {
                    name_lower.contains(term) || path_lower.contains(term)
                } else {
                    name_lower.contains(term)
                }
            }
            MatchToken::NotContains(term) => {
                if term.contains('\\') || term.contains('/') {
                    let norm_term = term.replace('/', "\\");
                    !path_lower.contains(&norm_term)
                } else if search_in_path {
                    !name_lower.contains(term) && !path_lower.contains(term)
                } else {
                    !name_lower.contains(term)
                }
            }
            MatchToken::Ext(ext) => Self::has_extension(name_lower, is_dir, ext),
            MatchToken::NotExt(ext) => !Self::has_extension(name_lower, is_dir, ext),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrClause {
    pub tokens: Vec<MatchToken>,
}

impl OrClause {
    pub fn matches(
        &self,
        name_lower: &str,
        path_lower: &str,
        is_dir: bool,
        search_in_path: bool,
    ) -> bool {
        if self.tokens.is_empty() {
            return true;
        }
        let has_positive = self
            .tokens
            .iter()
            .any(|t| matches!(t, MatchToken::Contains(_) | MatchToken::Ext(_)));
        if has_positive {
            self.tokens.iter().any(|t| match t {
                MatchToken::Contains(_) | MatchToken::Ext(_) => {
                    t.matches(name_lower, path_lower, is_dir, search_in_path)
                }
                MatchToken::NotContains(_) | MatchToken::NotExt(_) => false,
            })
        } else {
            self.tokens
                .iter()
                .all(|t| t.matches(name_lower, path_lower, is_dir, search_in_path))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub raw: String,
    pub and_clauses: Vec<OrClause>,
    /// ファイル / フォルダの絞り込み。パース結果ではなく UI トグルから設定する。
    pub kind: KindFilter,
    /// 更新日時の期間フィルタ。UI ドロップダウンから設定する。
    pub date_filter: DateFilter,
    /// 拡張子プリセット。UI ドロップダウンから設定する。
    pub ext_preset: ExtPreset,
    /// 親フォルダ名を含むフルパスを検索対象にするか。false なら名前のみ照合（/ や \ を含む語は例外）。
    pub search_in_path: bool,
}

impl SearchQuery {
    pub fn parse(input: &str) -> Self {
        let normalized = input.replace('\u{3000}', " ").trim().to_lowercase();

        if normalized.is_empty() {
            return Self {
                raw: input.to_string(),
                and_clauses: Vec::new(),
                kind: KindFilter::default(),
                date_filter: DateFilter::default(),
                ext_preset: ExtPreset::default(),
                search_in_path: false,
            };
        }

        let mut and_clauses = Vec::new();
        for part in normalized.split_whitespace() {
            let mut or_tokens = Vec::new();

            // `ext:pdf|xlsx` や `!ext:tmp|bak` のように先頭に ext: が付く省略形にも対応する
            let (clause_neg_ext, clause_ext, effective_part) =
                if let Some(rest) = part.strip_prefix("!ext:").or_else(|| part.strip_prefix("-ext:")) {
                    (true, false, rest)
                } else if let Some(rest) = part.strip_prefix("ext:") {
                    (false, true, rest)
                } else {
                    (false, false, part)
                };

            let or_parts: Vec<&str> = if effective_part.contains('|') {
                effective_part.split('|').collect()
            } else {
                vec![effective_part]
            };

            for item in or_parts {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }

                if clause_neg_ext {
                    let ext = item.trim_start_matches('.');
                    if !ext.is_empty() {
                        or_tokens.push(MatchToken::NotExt(ext.to_string()));
                    }
                } else if clause_ext {
                    let ext = item.strip_prefix("ext:").unwrap_or(item).trim_start_matches('.');
                    if !ext.is_empty() {
                        or_tokens.push(MatchToken::Ext(ext.to_string()));
                    }
                } else if let Some(stripped) =
                    item.strip_prefix("!ext:").or_else(|| item.strip_prefix("-ext:"))
                {
                    let ext = stripped.trim_start_matches('.');
                    if !ext.is_empty() {
                        or_tokens.push(MatchToken::NotExt(ext.to_string()));
                    }
                } else if let Some(stripped) = item.strip_prefix("ext:") {
                    let ext = stripped.trim_start_matches('.');
                    if !ext.is_empty() {
                        or_tokens.push(MatchToken::Ext(ext.to_string()));
                    }
                } else if let Some(stripped) =
                    item.strip_prefix('!').or_else(|| item.strip_prefix('-'))
                {
                    if !stripped.is_empty() {
                        or_tokens.push(MatchToken::NotContains(stripped.to_string()));
                    }
                } else {
                    or_tokens.push(MatchToken::Contains(item.to_string()));
                }
            }

            if !or_tokens.is_empty() {
                and_clauses.push(OrClause { tokens: or_tokens });
            }
        }

        Self {
            raw: input.to_string(),
            and_clauses,
            kind: KindFilter::default(),
            date_filter: DateFilter::default(),
            ext_preset: ExtPreset::default(),
            search_in_path: false,
        }
    }

    /// 絞り込みが一切ない（全件そのまま通る）状態か。
    pub fn is_empty(&self) -> bool {
        self.and_clauses.is_empty()
            && self.kind == KindFilter::Both
            && self.date_filter == DateFilter::All
            && self.ext_preset == ExtPreset::All
    }

    #[cfg(test)]
    pub fn matches(&self, entry: &FileEntry) -> bool {
        let cutoff = self.date_filter.cutoff_time(SystemTime::now());
        self.matches_with_cutoff(entry, cutoff)
    }

    pub fn matches_with_cutoff(&self, entry: &FileEntry, cutoff: Option<SystemTime>) -> bool {
        if !self.kind.accepts(entry.is_dir) {
            return false;
        }
        if !self.ext_preset.accepts(&entry.name_lower, entry.is_dir) {
            return false;
        }
        if let Some(min_time) = cutoff {
            match entry.modified {
                Some(mtime) if mtime >= min_time => {}
                _ => return false,
            }
        }
        if self.and_clauses.is_empty() {
            return true;
        }
        self.and_clauses.iter().all(|clause| {
            clause.matches(
                &entry.name_lower,
                &entry.path_lower,
                entry.is_dir,
                self.search_in_path,
            )
        })
    }
    /// 検索語のうちハイライト表示すべき正のマッチ語（Contains）を返す
    pub fn highlight_terms(&self) -> Vec<String> {
        let mut terms = Vec::new();
        for clause in &self.and_clauses {
            for token in &clause.tokens {
                if let MatchToken::Contains(term) = token {
                    if !term.is_empty() {
                        terms.push(term.replace('/', "\\"));
                    }
                }
            }
        }
        terms
    }
}

/// 対象文字列 `text` の中から `terms`（小文字正規化済み）に大文字小文字無視で一致する
/// UTF-8 バイト範囲のリスト（ソート・重複マージ済み）を返す。
pub fn find_highlight_ranges(text: &str, terms: &[String]) -> Vec<(usize, usize)> {
    if text.is_empty() || terms.is_empty() {
        return Vec::new();
    }

    // 元文字列のバイト境界を壊さないよう、小文字化後の1文字ごとに元のバイト区間を対応付ける。
    let mut lower_chars: Vec<(char, usize, usize)> = Vec::with_capacity(text.len());
    for (byte_start, ch) in text.char_indices() {
        let byte_end = byte_start + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            lower_chars.push((lower_ch, byte_start, byte_end));
        }
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for term in terms {
        let needle: Vec<char> = term.chars().collect();
        if needle.is_empty() || needle.len() > lower_chars.len() {
            continue;
        }
        let max_start = lower_chars.len() - needle.len();
        let mut i = 0;
        while i <= max_start {
            let matched = needle
                .iter()
                .enumerate()
                .all(|(offset, &nc)| lower_chars[i + offset].0 == nc);
            if matched {
                let start_byte = lower_chars[i].1;
                let end_byte = lower_chars[i + needle.len() - 1].2;
                ranges.push((start_byte, end_byte));
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }

    if ranges.is_empty() {
        return ranges;
    }

    ranges.sort_unstable_by_key(|&(start, end)| (start, end));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                if end > last.1 {
                    last.1 = end;
                }
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

/// Rayonによる高速並列検索 ＋ 指定ソートモード適用済みインデックス配列と総ヒット件数を返す
pub fn filter_indices_parallel(
    entries: &[Arc<FileEntry>],
    query: &SearchQuery,
    sort_mode: SortMode,
    limit: usize,
) -> (Vec<usize>, usize) {
    if entries.is_empty() {
        return (Vec::new(), 0);
    }

    let cutoff = query.date_filter.cutoff_time(SystemTime::now());

    let mut matched_indices: Vec<usize> = if query.is_empty() {
        (0..entries.len()).collect()
    } else {
        (0..entries.len())
            .into_par_iter()
            .filter(|&i| query.matches_with_cutoff(&entries[i], cutoff))
            .collect()
    };

    let total_matches = matched_indices.len();

    // 全ヒットをソートしてから切り詰めず、先に上位 limit 件だけを選ぶ。
    // 大量ヒット時の計算量を O(n log n) から概ね O(n + limit log limit) に抑える。
    match sort_mode {
        SortMode::DateDesc => {
            sort_top_indices(&mut matched_indices, limit, |&a, &b| {
                entries[b]
                    .modified
                    .cmp(&entries[a].modified)
                    .then_with(|| entries[a].path_lower.cmp(&entries[b].path_lower))
            });
        }
        SortMode::DateAsc => {
            sort_top_indices(&mut matched_indices, limit, |&a, &b| {
                entries[a]
                    .modified
                    .cmp(&entries[b].modified)
                    .then_with(|| entries[a].path_lower.cmp(&entries[b].path_lower))
            });
        }
        SortMode::NameAsc => {
            sort_top_indices(&mut matched_indices, limit, |&a, &b| {
                entries[a]
                    .name_lower
                    .cmp(&entries[b].name_lower)
                    .then_with(|| entries[a].path_lower.cmp(&entries[b].path_lower))
            });
        }
        SortMode::NameDesc => {
            sort_top_indices(&mut matched_indices, limit, |&a, &b| {
                entries[b]
                    .name_lower
                    .cmp(&entries[a].name_lower)
                    .then_with(|| entries[a].path_lower.cmp(&entries[b].path_lower))
            });
        }
        SortMode::PathAsc => {
            sort_top_indices(&mut matched_indices, limit, |&a, &b| {
                entries[a]
                    .path_lower
                    .cmp(&entries[b].path_lower)
                    .then_with(|| a.cmp(&b))
            });
        }
        SortMode::PathDesc => {
            sort_top_indices(&mut matched_indices, limit, |&a, &b| {
                entries[b]
                    .path_lower
                    .cmp(&entries[a].path_lower)
                    .then_with(|| a.cmp(&b))
            });
        }
    }

    (matched_indices, total_matches)
}

fn sort_top_indices<F>(indices: &mut Vec<usize>, limit: usize, mut compare: F)
where
    F: FnMut(&usize, &usize) -> Ordering,
{
    if limit == 0 {
        indices.clear();
        return;
    }

    if indices.len() > limit {
        indices.select_nth_unstable_by(limit, &mut compare);
        indices.truncate(limit);
    }
    indices.sort_unstable_by(compare);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn test_query_normalization_and() {
        let q = SearchQuery::parse("Rust　2026　PDF");
        assert_eq!(q.and_clauses.len(), 3);

        let entry = FileEntry::new(
            "Rust_Guide_2026.pdf".to_string(),
            "C:\\Docs\\Rust_Guide_2026.pdf".to_string(),
            false,
            100,
            None,
        );
        assert!(q.matches(&entry));
    }

    #[test]
    fn test_filter_indices_and_sort() {
        let now = SystemTime::now();
        let older = now - Duration::from_secs(3600);

        let entry_a = Arc::new(FileEntry::new(
            "alpha.txt".to_string(),
            "C:\\alpha.txt".to_string(),
            false,
            10,
            Some(older),
        ));
        let entry_z = Arc::new(FileEntry::new(
            "zebra.txt".to_string(),
            "C:\\zebra.txt".to_string(),
            false,
            10,
            Some(now),
        ));

        let list = vec![entry_a, entry_z];
        let q = SearchQuery::parse("");

        // 日付降順 (zebraが最初)
        let (res_date, total_date) = filter_indices_parallel(&list, &q, SortMode::DateDesc, 10);
        assert_eq!(total_date, 2);
        assert_eq!(res_date[0], 1);

        // 名前昇順 (alphaが最初)
        let (res_name, total_name) = filter_indices_parallel(&list, &q, SortMode::NameAsc, 10);
        assert_eq!(total_name, 2);
        assert_eq!(res_name[0], 0);
    }

    #[test]
    fn test_partial_sort_returns_correct_top_results() {
        let now = SystemTime::now();
        let names = ["delta", "alpha", "echo", "charlie", "bravo"];
        let list: Vec<Arc<FileEntry>> = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                Arc::new(FileEntry::new(
                    format!("{name}.txt"),
                    format!("C:\\{:02}_{name}.txt", names.len() - index),
                    false,
                    10,
                    Some(now - Duration::from_secs(index as u64)),
                ))
            })
            .collect();
        let query = SearchQuery::parse("");

        let (name_asc, total) = filter_indices_parallel(&list, &query, SortMode::NameAsc, 3);
        assert_eq!(total, 5);
        let name_asc_values: Vec<&str> = name_asc
            .iter()
            .map(|&index| list[index].file_name.as_str())
            .collect();
        assert_eq!(name_asc_values, ["alpha.txt", "bravo.txt", "charlie.txt"]);

        let (name_desc, total_desc) = filter_indices_parallel(&list, &query, SortMode::NameDesc, 3);
        assert_eq!(total_desc, 5);
        let name_desc_values: Vec<&str> = name_desc
            .iter()
            .map(|&index| list[index].file_name.as_str())
            .collect();
        assert_eq!(name_desc_values, ["echo.txt", "delta.txt", "charlie.txt"]);

        let (date_desc, _) = filter_indices_parallel(&list, &query, SortMode::DateDesc, 2);
        assert_eq!(date_desc, [0, 1]);

        let (date_asc, _) = filter_indices_parallel(&list, &query, SortMode::DateAsc, 2);
        assert_eq!(date_asc, [4, 3]);

        let (path_asc, _) = filter_indices_parallel(&list, &query, SortMode::PathAsc, 2);
        assert_eq!(path_asc, [4, 3]);

        let (empty, total_empty) = filter_indices_parallel(&list, &query, SortMode::NameAsc, 0);
        assert!(empty.is_empty());
        assert_eq!(total_empty, 5);
    }

    #[test]
    fn test_search_in_path_toggle_and_slash_override() {
        let entry = FileEntry::new(
            "invoice.pdf".to_string(),
            "C:\\Projects\\2026\\ClientA\\invoice.pdf".to_string(),
            false,
            100,
            None,
        );

        // デフォルト（search_in_path = false）では親フォルダ名にはヒットしない
        let q_name_only = SearchQuery::parse("clienta");
        assert!(!q_name_only.matches(&entry));

        // ファイル名そのものにはヒットする
        let q_file_name = SearchQuery::parse("invoice");
        assert!(q_file_name.matches(&entry));

        // 名前のみモードでも / や \ を含む語は自動でパス照合される
        let q_slash = SearchQuery::parse("2026/clienta");
        assert!(q_slash.matches(&entry));

        // search_in_path = true なら親フォルダ名でもヒットする
        let mut q_with_path = SearchQuery::parse("clienta invoice");
        q_with_path.search_in_path = true;
        assert!(q_with_path.matches(&entry));

        // NOT 検索も search_in_path に追従する
        let q_not_name_only = SearchQuery::parse("!clienta");
        assert!(q_not_name_only.matches(&entry));

        let mut q_not_with_path = SearchQuery::parse("!clienta");
        q_not_with_path.search_in_path = true;
        assert!(!q_not_with_path.matches(&entry));
    }

    #[test]
    fn test_date_filter_matches() {
        let now = SystemTime::now();
        let recent = FileEntry::new(
            "recent.txt".to_string(),
            "C:\\recent.txt".to_string(),
            false,
            10,
            Some(now),
        );
        let ten_days_ago = FileEntry::new(
            "ten_days.txt".to_string(),
            "C:\\ten_days.txt".to_string(),
            false,
            10,
            Some(now - Duration::from_secs(10 * 86_400)),
        );
        let two_years_ago = FileEntry::new(
            "old.txt".to_string(),
            "C:\\old.txt".to_string(),
            false,
            10,
            Some(now - Duration::from_secs(730 * 86_400)),
        );
        let no_mtime = FileEntry::new(
            "unknown.txt".to_string(),
            "C:\\unknown.txt".to_string(),
            false,
            10,
            None,
        );

        let mut q = SearchQuery::parse("");
        q.date_filter = DateFilter::All;
        assert!(q.matches(&recent));
        assert!(q.matches(&two_years_ago));
        assert!(q.matches(&no_mtime));

        q.date_filter = DateFilter::Today;
        assert!(q.matches(&recent));
        assert!(!q.matches(&ten_days_ago));
        assert!(!q.matches(&no_mtime));

        q.date_filter = DateFilter::Last7Days;
        assert!(q.matches(&recent));
        assert!(!q.matches(&ten_days_ago));

        q.date_filter = DateFilter::Last30Days;
        assert!(q.matches(&recent));
        assert!(q.matches(&ten_days_ago));
        assert!(!q.matches(&two_years_ago));

        q.date_filter = DateFilter::LastYear;
        assert!(q.matches(&ten_days_ago));
        assert!(!q.matches(&two_years_ago));
    }

    #[test]
    fn test_find_highlight_ranges_case_insensitive_and_japanese() {
        let q = SearchQuery::parse("Rust　設計 !除外");
        let terms = q.highlight_terms();
        assert_eq!(terms, vec!["rust".to_string(), "設計".to_string()]);

        let text = "2026_RUST_基本設計書.pdf";
        let ranges = find_highlight_ranges(text, &terms);
        let slices: Vec<&str> = ranges.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(slices, vec!["RUST", "設計"]);

        // 重複する語が綺麗にマージされること
        let overlap_terms = vec!["設計".to_string(), "計書".to_string()];
        let overlap_ranges = find_highlight_ranges(text, &overlap_terms);
        let overlap_slices: Vec<&str> = overlap_ranges.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(overlap_slices, vec!["設計書"]);
    }

    #[test]
    fn test_ext_preset_and_ext_query_syntax() {
        let pdf = FileEntry::new(
            "report.pdf".to_string(),
            "C:\\Docs\\report.pdf".to_string(),
            false,
            10,
            None,
        );
        let pdf_named_txt = FileEntry::new(
            "pdf_memo.txt".to_string(),
            "C:\\Docs\\pdf_memo.txt".to_string(),
            false,
            10,
            None,
        );
        let excel = FileEntry::new(
            "budget.xlsx".to_string(),
            "C:\\Docs\\budget.xlsx".to_string(),
            false,
            10,
            None,
        );
        let dir = FileEntry::new(
            "notes.pdf".to_string(),
            "C:\\Docs\\notes.pdf".to_string(),
            true,
            0,
            None,
        );

        // ext:pdf は拡張子完全一致で、pdf_memo.txt やフォルダにはマッチしない
        let q_ext = SearchQuery::parse("ext:pdf");
        assert!(q_ext.matches(&pdf));
        assert!(!q_ext.matches(&pdf_named_txt));
        assert!(!q_ext.matches(&dir));

        // ext:pdf|xlsx の OR 指定
        let q_ext_or = SearchQuery::parse("ext:pdf|xlsx");
        assert!(q_ext_or.matches(&pdf));
        assert!(q_ext_or.matches(&excel));
        assert!(!q_ext_or.matches(&pdf_named_txt));

        // !ext:txt による除外
        let q_not_ext = SearchQuery::parse("!ext:txt");
        assert!(q_not_ext.matches(&pdf));
        assert!(!q_not_ext.matches(&pdf_named_txt));

        // ExtPreset::Excel の確認
        let mut q_preset = SearchQuery::parse("");
        q_preset.ext_preset = ExtPreset::Excel;
        assert!(q_preset.matches(&excel));
        assert!(!q_preset.matches(&pdf));
        assert!(!q_preset.matches(&dir));
    }
}
