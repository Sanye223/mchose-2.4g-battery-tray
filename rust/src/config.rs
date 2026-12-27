//! 与 Python 版共用的配置/电量记录格式。
//! 路径固定为 %APPDATA%\MchoseBattery，JSON 字段保持兼容。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::util;

pub const MAX_HISTORY: usize = 800;
pub const MAX_JUMP: i32 = 10;
pub const RECORD_MAX_DELTA: i32 = 10;

pub const INTERVALS: &[(u64, &str)] = &[
    (30, "30 秒"),
    (60, "1 分钟"),
    (120, "2 分钟"),
    (300, "5 分钟"),
    (600, "10 分钟"),
];
pub const THRESHOLDS: &[(u32, &str)] = &[(10, "10%"), (20, "20%"), (30, "30%"), (40, "40%")];
pub const STYLES: &[(&str, &str)] = &[
    ("mouse", "鼠标样式"),
    ("battery", "电池样式"),
    ("number", "数字样式"),
    ("ring", "圆环样式"),
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub interval: u64,
    pub low: u32,
    pub style: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval: 60,
            low: 20,
            style: "mouse".into(),
        }
    }
}

impl Config {
    pub fn normalized(mut self) -> Self {
        if !STYLES.iter().any(|(k, _)| *k == self.style) {
            self.style = "mouse".into();
        }
        if self.interval < 5 {
            self.interval = 5;
        }
        if self.interval > 86_400 {
            self.interval = 86_400;
        }
        self
    }
}

pub fn load_config() -> Config {
    let mut cfg = Config::default();
    let Ok(text) = std::fs::read_to_string(util::cfg_path()) else {
        return cfg;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return cfg;
    };
    if !v.is_object() {
        return cfg;
    }
    if let Some(n) = v.get("interval").and_then(|x| x.as_i64()) {
        cfg.interval = n.max(0) as u64;
    }
    if let Some(n) = v.get("low").and_then(|x| x.as_i64()) {
        cfg.low = n.clamp(0, 100) as u32;
    }
    if let Some(s) = v.get("style").and_then(|x| x.as_str()) {
        cfg.style = s.to_string();
    }
    cfg.normalized()
}

pub fn save_config(cfg: &Config) {
    let _ = std::fs::create_dir_all(util::data_dir());
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(util::cfg_path(), text);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct HistoryEntry {
    pub t: String,
    pub from: i32,
    pub to: i32,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub charging: bool,
}

impl HistoryEntry {
    pub fn delta(&self) -> i32 {
        self.to - self.from
    }
}

/// 宽容读取：Python 版用 dict.get 读取，缺字段/未知字段都不应让整份历史丢失。
pub fn load_history() -> Vec<HistoryEntry> {
    let Ok(text) = std::fs::read_to_string(util::history_path()) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .map(|e| {
            let int = |k: &str| e.get(k).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
            let charging = match e.get("charging") {
                Some(Value::Bool(b)) => *b,
                Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
                Some(Value::String(s)) => !s.is_empty(),
                Some(Value::Null) | None => false,
                Some(other) => !other.is_null(),
            };
            HistoryEntry {
                t: e.get("t")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                from: int("from"),
                to: int("to"),
                mode: e
                    .get("mode")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                charging,
            }
        })
        .collect()
}

pub fn save_history(rows: &[HistoryEntry]) {
    let _ = std::fs::create_dir_all(util::data_dir());
    let start = rows.len().saturating_sub(MAX_HISTORY);
    let slice = &rows[start..];
    match serde_json::to_string_pretty(slice) {
        Ok(text) => {
            let tmp = util::data_dir().join("history.json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, util::history_path());
            }
        }
        Err(e) => util::log(&format!("电量记录写入失败：{e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_round_trip() {
        let rows = vec![HistoryEntry {
            t: "2026-11-15 10:20:30".into(),
            from: 80,
            to: 79,
            mode: "2.4G 无线".into(),
            charging: false,
        }];
        let text = serde_json::to_string(&rows).unwrap();
        let back: Vec<HistoryEntry> = serde_json::from_str(&text).unwrap();
        assert_eq!(rows, back);
    }

    #[test]
    fn weekday_matches_python() {
        // 2026-11-15 是周日；2026-12-27 也是周日。
        assert_eq!(util::weekday_cn("2026-11-15 10:00:00"), Some("周日"));
        assert_eq!(util::weekday_cn("2026-12-27 00:00:00"), Some("周日"));
        assert_eq!(util::weekday_cn("1970-01-01 00:00:00"), Some("周四"));
    }
}
