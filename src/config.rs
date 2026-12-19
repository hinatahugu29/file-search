use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortMode {
    #[default]
    DateDesc, // 更新日時: 新しい順 (デフォルト)
    DateAsc,  // 更新日時: 古い順
    NameAsc,  // ファイル名: 昇順 (A-Z / あ-ん)
    NameDesc, // ファイル名: 降順 (Z-A / ん-あ)
    PathAsc,  // パス名: 昇順
    PathDesc, // パス名: 降順
}

/// 結果一覧に出す種別のフィルタ。ツールバーのトグルで切り替える。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KindFilter {
    #[default]
    Both, // ファイル＋フォルダ
    FilesOnly, // ファイルのみ
    DirsOnly,  // フォルダのみ
}

impl KindFilter {
    pub fn accepts(&self, is_dir: bool) -> bool {
        match self {
            KindFilter::Both => true,
            KindFilter::FilesOnly => !is_dir,
            KindFilter::DirsOnly => is_dir,
        }
    }
}

/// 更新日時の期間フィルタ。サマリー行右端のドロップダウンで切り替える。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFilter {
    #[default]
    All, // すべて
    Today,      // 今日（当日 00:00 以降）
    Last7Days,  // 7日以内
    Last30Days, // 30日以内
    LastYear,   // 1年以内
}

impl DateFilter {
    pub const ALL_VARIANTS: [DateFilter; 5] = [
        DateFilter::All,
        DateFilter::Today,
        DateFilter::Last7Days,
        DateFilter::Last30Days,
        DateFilter::LastYear,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            DateFilter::All => "すべて",
            DateFilter::Today => "今日",
            DateFilter::Last7Days => "7日以内",
            DateFilter::Last30Days => "30日以内",
            DateFilter::LastYear => "1年以内",
        }
    }

    /// フィルタ基準となる下限日時を返す（`All` の場合は `None`）。
    pub fn cutoff_time(&self, now: std::time::SystemTime) -> Option<std::time::SystemTime> {
        use std::time::Duration;

        match self {
            DateFilter::All => None,
            DateFilter::Today => {
                let local_now: chrono::DateTime<chrono::Local> = now.into();
                let start_of_day = local_now
                    .date_naive()
                    .and_hms_opt(0, 0, 0)
                    .and_then(|naive| naive.and_local_timezone(chrono::Local).earliest());
                if let Some(dt) = start_of_day {
                    Some(dt.into())
                } else {
                    now.checked_sub(Duration::from_secs(86_400))
                }
            }
            DateFilter::Last7Days => now.checked_sub(Duration::from_secs(7 * 86_400)),
            DateFilter::Last30Days => now.checked_sub(Duration::from_secs(30 * 86_400)),
            DateFilter::LastYear => now.checked_sub(Duration::from_secs(365 * 86_400)),
        }
    }
}

/// 拡張子の用途グループプリセット。サマリー行右端のドロップダウンで切り替える。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtPreset {
    #[default]
    All, // すべて
    Pdf,        // PDF
    Excel,      // Excel / CSV
    Word,       // Word
    PowerPoint, // PowerPoint
    Image,      // 画像
    Text,       // テキスト・設定ファイル
}

impl ExtPreset {
    pub const ALL_VARIANTS: [ExtPreset; 7] = [
        ExtPreset::All,
        ExtPreset::Pdf,
        ExtPreset::Excel,
        ExtPreset::Word,
        ExtPreset::PowerPoint,
        ExtPreset::Image,
        ExtPreset::Text,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ExtPreset::All => "すべて",
            ExtPreset::Pdf => "PDF",
            ExtPreset::Excel => "Excel",
            ExtPreset::Word => "Word",
            ExtPreset::PowerPoint => "PowerPoint",
            ExtPreset::Image => "画像",
            ExtPreset::Text => "テキスト",
        }
    }

    pub fn extensions(&self) -> &'static [&'static str] {
        match self {
            ExtPreset::All => &[],
            ExtPreset::Pdf => &["pdf"],
            ExtPreset::Excel => &["xlsx", "xlsm", "xls", "xlsb", "csv"],
            ExtPreset::Word => &["docx", "doc"],
            ExtPreset::PowerPoint => &["pptx", "ppt"],
            ExtPreset::Image => &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico"],
            ExtPreset::Text => &["txt", "md", "log", "json", "yaml", "yml", "toml", "xml"],
        }
    }

    pub fn accepts(&self, name_lower: &str, is_dir: bool) -> bool {
        if *self == ExtPreset::All {
            return true;
        }
        if is_dir {
            return false;
        }
        let Some((_, ext)) = name_lower.rsplit_once('.') else {
            return false;
        };
        self.extensions().contains(&ext)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub last_target_dir: String,
    pub max_results: usize,
    pub favorites: Vec<Bookmark>,
    pub recent_folders: Vec<String>,
    pub show_sidebar: bool,
    #[serde(default)]
    pub sort_mode: SortMode,
    #[serde(default)]
    pub kind_filter: KindFilter,
    /// 検索対象に親フォルダ名（フルパス）も含めるか。false のときは名前のみ照合。
    #[serde(default)]
    pub search_in_path: bool,
    /// 左ペイン（ファイル名＋更新日時）の幅。境界ドラッグで変わる。
    #[serde(default = "default_name_pane_width")]
    pub name_pane_width: f32,
    /// 前回開いていたタブのフォルダ一覧（次回起動時に復元）
    #[serde(default)]
    pub open_tabs: Vec<String>,
    /// 前回アクティブだったタブのインデックス
    #[serde(default)]
    pub active_tab_index: usize,
    /// 走査時に除外フォルダをスキップするか
    #[serde(default = "default_use_excluded_folders")]
    pub use_excluded_folders: bool,
    /// 走査から除外するフォルダ名（大文字・小文字無視）
    #[serde(default = "default_excluded_folders")]
    pub excluded_folders: Vec<String>,
}

fn default_name_pane_width() -> f32 {
    420.0
}

fn default_use_excluded_folders() -> bool {
    true
}

fn default_excluded_folders() -> Vec<String> {
    vec![
        ".git".to_string(),
        "node_modules".to_string(),
        "target".to_string(),
    ]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            last_target_dir: String::new(),
            max_results: 500,
            favorites: Vec::new(),
            recent_folders: Vec::new(),
            show_sidebar: true,
            sort_mode: SortMode::DateDesc,
            kind_filter: KindFilter::Both,
            search_in_path: false,
            name_pane_width: default_name_pane_width(),
            open_tabs: Vec::new(),
            active_tab_index: 0,
            use_excluded_folders: default_use_excluded_folders(),
            excluded_folders: default_excluded_folders(),
        }
    }
}

impl AppConfig {
    fn get_config_path() -> Option<PathBuf> {
        if let Some(proj_dirs) = ProjectDirs::from("com", "Antigravity", "FileSearchApp") {
            let config_dir = proj_dirs.config_dir();
            let _ = fs::create_dir_all(config_dir);
            Some(config_dir.join("config.json"))
        } else {
            Some(PathBuf::from("config.json"))
        }
    }

    pub fn load() -> Self {
        if let Some(path) = Self::get_config_path() {
            if path.exists() {
                if let Ok(content) = fs::read_to_string(path) {
                    if let Ok(config) = serde_json::from_str(&content) {
                        return config;
                    }
                }
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Some(path) = Self::get_config_path() {
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = fs::write(path, json);
            }
        }
    }

    pub fn add_recent_folder(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_folders.retain(|p| p != trimmed);
        self.recent_folders.insert(0, trimmed.to_string());
        if self.recent_folders.len() > 15 {
            self.recent_folders.truncate(15);
        }
    }

    pub fn add_favorite(&mut self, name: Option<String>, path: &str) {
        let trimmed_path = path.trim();
        if trimmed_path.is_empty() {
            return;
        }

        let default_name = Path::new(trimmed_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| trimmed_path.to_string());

        let final_name = name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_name);

        self.favorites.retain(|b| b.path != trimmed_path);
        self.favorites.push(Bookmark {
            name: final_name,
            path: trimmed_path.to_string(),
        });
    }

    pub fn remove_favorite(&mut self, index: usize) {
        if index < self.favorites.len() {
            self.favorites.remove(index);
        }
    }

    pub fn clear_recents(&mut self) {
        self.recent_folders.clear();
    }

    pub fn active_excluded_folders(&self) -> Vec<String> {
        if !self.use_excluded_folders {
            return Vec::new();
        }
        self.excluded_folders
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn add_excluded_folder(&mut self, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let lower = trimmed.to_lowercase();
        if self
            .excluded_folders
            .iter()
            .any(|existing| existing.trim().to_lowercase() == lower)
        {
            return false;
        }
        self.excluded_folders.push(trimmed.to_string());
        true
    }

    pub fn remove_excluded_folder(&mut self, index: usize) {
        if index < self.excluded_folders.len() {
            self.excluded_folders.remove(index);
        }
    }

    pub fn reset_excluded_folders(&mut self) {
        self.excluded_folders = default_excluded_folders();
    }
}
