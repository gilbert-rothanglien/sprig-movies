use crate::{
    config::app_data_dir,
    tmdb::{MediaItem, MediaKind},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_RECENT: usize = 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WatchEntry {
    pub item: MediaItem,
    pub season: i32,
    pub episode: i32,
    pub provider_id: String,
    pub played_at: u64,
}

impl WatchEntry {
    pub fn badge_text(&self) -> String {
        match self.item.kind {
            MediaKind::Movie => "RESUME".into(),
            MediaKind::Tv => format!("S{:02}·E{:02}", self.season.max(1), self.episode.max(1)),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct RawHistory {
    #[serde(default)]
    recent: Vec<WatchEntry>,
    #[serde(default)]
    watched_episodes: HashMap<u64, Vec<(i32, i32)>>,
}

pub struct WatchHistory {
    path: PathBuf,
    pub recent: Vec<WatchEntry>,
    watched_episodes: HashMap<u64, Vec<(i32, i32)>>,
}

impl WatchHistory {
    pub fn load() -> Self {
        let path = app_data_dir().join("history.json");
        let raw = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<RawHistory>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            recent: raw.recent,
            watched_episodes: raw.watched_episodes,
        }
    }

    pub fn record(&mut self, item: &MediaItem, season: i32, episode: i32, provider_id: &str) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let s = season.max(1);
        let e = episode.max(1);

        self.recent
            .retain(|r| !(r.item.kind == item.kind && r.item.id == item.id));
        self.recent.insert(
            0,
            WatchEntry {
                item: item.clone(),
                season: s,
                episode: e,
                provider_id: provider_id.to_string(),
                played_at: now,
            },
        );
        self.recent.truncate(MAX_RECENT);

        if item.kind == MediaKind::Tv {
            let list = self.watched_episodes.entry(item.id).or_default();
            if !list.contains(&(s, e)) {
                list.push((s, e));
            }
        }
        self.save();
    }

    pub fn is_episode_watched(&self, tv_id: u64, season: i32, episode: i32) -> bool {
        self.watched_episodes
            .get(&tv_id)
            .is_some_and(|list| list.contains(&(season, episode)))
    }

    pub fn watched_count_for_season(&self, tv_id: u64, season: i32) -> usize {
        self.watched_episodes
            .get(&tv_id)
            .map_or(0, |list| list.iter().filter(|(s, _)| *s == season).count())
    }

    pub fn clear(&mut self) {
        self.recent.clear();
        self.watched_episodes.clear();
        self.save();
    }

    fn save(&self) {
        let raw = RawHistory {
            recent: self.recent.clone(),
            watched_episodes: self.watched_episodes.clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&raw) {
            let _ = fs::write(&self.path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_recent_and_watched_episodes() {
        let mut h = WatchHistory {
            path: std::env::temp_dir().join("sprig_history_unit_test.json"),
            recent: Vec::new(),
            watched_episodes: HashMap::new(),
        };
        let tv = MediaItem {
            id: 999,
            kind: MediaKind::Tv,
            title: "Test Show".into(),
            overview: String::new(),
            poster_path: None,
            backdrop_path: None,
            release_date: "2026-01-01".into(),
            vote_average: 8.5,
            genre_ids: Vec::new(),
        };
        h.record(&tv, 1, 2, "vidsrc_sh");
        assert_eq!(h.recent.len(), 1);
        assert_eq!(h.recent[0].badge_text(), "S01·E02");
        assert!(h.is_episode_watched(999, 1, 2));
        assert!(!h.is_episode_watched(999, 1, 3));
        assert_eq!(h.watched_count_for_season(999, 1), 1);
        h.record(&tv, 1, 3, "vidsrc_cc");
        assert_eq!(h.recent.len(), 1);
        assert_eq!(h.recent[0].badge_text(), "S01·E03");
        let _ = fs::remove_file(&h.path);
    }
}
