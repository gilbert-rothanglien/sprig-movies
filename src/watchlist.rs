use crate::{
    config::app_data_dir,
    tmdb::{MediaItem, MediaKind},
};
use std::{fs, path::PathBuf};

pub struct Watchlist {
    path: PathBuf,
    pub items: Vec<MediaItem>,
}

impl Watchlist {
    pub fn load() -> Self {
        let path = app_data_dir().join("watchlist.json");
        let items = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<MediaItem>>(&s).ok())
            .unwrap_or_default();
        Self { path, items }
    }

    pub fn contains(&self, kind: MediaKind, id: u64) -> bool {
        self.items.iter().any(|m| m.kind == kind && m.id == id)
    }

    pub fn toggle(&mut self, item: &MediaItem) -> bool {
        if let Some(pos) = self
            .items
            .iter()
            .position(|m| m.kind == item.kind && m.id == item.id)
        {
            self.items.remove(pos);
            self.save();
            false
        } else {
            self.items.insert(0, item.clone());
            self.save();
            true
        }
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.items) {
            let _ = fs::write(&self.path, json);
        }
    }
}
