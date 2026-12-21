use crate::{config::app_data_dir, tmdb::MediaKind};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug)]
pub struct EmbedProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub domain: &'static str,
    pub description: &'static str,
    pub is_default: bool,
}

pub const PROVIDERS: &[EmbedProvider] = &[
    EmbedProvider {
        id: "vidsrc_sh",
        name: "VidSrc.sh",
        domain: "vidsrc.sh",
        description: "Default official VidSrc mirror with auto-next and subtitle language support.",
        is_default: true,
    },
    EmbedProvider {
        id: "vidsrc_to",
        name: "VidSrc.to",
        domain: "vidsrc.to",
        description: "Classic VidSrc.to path-based TMDB embed API.",
        is_default: false,
    },
    EmbedProvider {
        id: "vidsrc_cc",
        name: "VidSrc.cc",
        domain: "vidsrc.cc",
        description: "VidSrc v2 embed player with clean TMDB movie & episode routing.",
        is_default: false,
    },
    EmbedProvider {
        id: "vidsrc_me",
        name: "VidSrc.me",
        domain: "vidsrc.me",
        description: "Query-string TMDB embed endpoint (?tmdb=...).",
        is_default: false,
    },
    EmbedProvider {
        id: "videasy",
        name: "Videasy",
        domain: "player.videasy.org",
        description: "Modern themed player with built-in episode selector.",
        is_default: false,
    },
    EmbedProvider {
        id: "vidlink",
        name: "VidLink",
        domain: "vidlink.pro",
        description: "Fast multi-source player with custom accent theming.",
        is_default: false,
    },
    EmbedProvider {
        id: "embed_su",
        name: "Embed.su",
        domain: "embed.su",
        description: "Multi-server aggregation fallback embed.",
        is_default: false,
    },
    EmbedProvider {
        id: "2embed",
        name: "2Embed",
        domain: "www.2embed.cc",
        description: "Legacy fallback embed endpoint for movies and series.",
        is_default: false,
    },
];

pub const SUB_LANGS: &[(&str, &str)] = &[
    ("en", "EN"),
    ("es", "ES"),
    ("fr", "FR"),
    ("de", "DE"),
    ("hi", "HI"),
    ("ja", "JA"),
    ("ko", "KO"),
];

pub fn find_provider(id: &str) -> &'static EmbedProvider {
    PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&PROVIDERS[0])
}

pub fn next_provider_id(current_id: &str) -> &'static str {
    let idx = PROVIDERS
        .iter()
        .position(|p| p.id == current_id)
        .unwrap_or(0);
    PROVIDERS[(idx + 1) % PROVIDERS.len()].id
}

pub fn is_allowed_external_url(url: &str) -> bool {
    if url.starts_with("https://www.youtube.com/")
        || url.starts_with("https://www.themoviedb.org/")
    {
        return true;
    }
    PROVIDERS
        .iter()
        .any(|p| url.starts_with(&format!("https://{}/", p.domain)))
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    pub provider_id: String,
    pub autoplay: bool,
    pub sub_lang: String,
    #[serde(default = "default_true")]
    pub block_popups: bool,
    #[serde(default = "default_true")]
    pub block_ads: bool,
    #[serde(default)]
    pub tmdb_rat_override: String,
    #[serde(default)]
    pub tmdb_api_override: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            provider_id: PROVIDERS[0].id.into(),
            autoplay: true,
            sub_lang: "en".into(),
            block_popups: true,
            block_ads: true,
            tmdb_rat_override: String::new(),
            tmdb_api_override: String::new(),
        }
    }
}

/// Quick reachability probe for Settings "Test Servers" button.
pub fn probe_provider(domain: &str) -> Result<u128, String> {
    use std::time::{Duration, Instant};
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(4))
        .timeout(Duration::from_secs(5))
        .build();
    let url = format!("https://{domain}/");
    let start = Instant::now();
    match agent.head(&url).call() {
        Ok(_) => Ok(start.elapsed().as_millis()),
        Err(ureq::Error::Status(_, _)) => Ok(start.elapsed().as_millis()),
        Err(ureq::Error::Transport(t)) => Err(format!("{t}")),
    }
}

impl AppSettings {
    fn path() -> PathBuf {
        app_data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let mut s = fs::read_to_string(Self::path())
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default();
        if !PROVIDERS.iter().any(|p| p.id == s.provider_id) {
            s.provider_id = PROVIDERS[0].id.into();
        }
        if !SUB_LANGS.iter().any(|(c, _)| *c == s.sub_lang) {
            s.sub_lang = "en".into();
        }
        s
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::path(), json);
        }
    }

    pub fn build_embed_url(
        &self,
        provider_id: &str,
        kind: MediaKind,
        tmdb_id: u64,
        season: i32,
        episode: i32,
    ) -> String {
        let s = season.max(1);
        let e = episode.max(1);
        let ap = if self.autoplay { 1 } else { 0 };
        let ap_bool = if self.autoplay { "true" } else { "false" };
        let lang = self.sub_lang.as_str();

        match (provider_id, kind) {
            ("vidsrc_sh", MediaKind::Movie) => {
                format!("https://vidsrc.sh/embed/movie/{tmdb_id}?autoplay={ap}&ds_lang={lang}")
            }
            ("vidsrc_sh", MediaKind::Tv) => {
                format!(
                    "https://vidsrc.sh/embed/tv/{tmdb_id}/{s}/{e}?autonext=1&autoplay={ap}&ds_lang={lang}"
                )
            }
            ("vidsrc_to", MediaKind::Movie) => {
                format!("https://vidsrc.to/embed/movie/{tmdb_id}")
            }
            ("vidsrc_to", MediaKind::Tv) => {
                format!("https://vidsrc.to/embed/tv/{tmdb_id}/{s}/{e}")
            }
            ("vidsrc_cc", MediaKind::Movie) => {
                format!("https://vidsrc.cc/v2/embed/movie/{tmdb_id}?autoPlay={ap_bool}")
            }
            ("vidsrc_cc", MediaKind::Tv) => {
                format!("https://vidsrc.cc/v2/embed/tv/{tmdb_id}/{s}/{e}?autoPlay={ap_bool}")
            }
            ("vidsrc_me", MediaKind::Movie) => {
                format!("https://vidsrc.me/embed/movie?tmdb={tmdb_id}&autoplay={ap}")
            }
            ("vidsrc_me", MediaKind::Tv) => {
                format!(
                    "https://vidsrc.me/embed/tv?tmdb={tmdb_id}&season={s}&episode={e}&autoplay={ap}"
                )
            }
            ("videasy", MediaKind::Movie) => {
                format!("https://player.videasy.org/movie/{tmdb_id}?color=22C55E")
            }
            ("videasy", MediaKind::Tv) => {
                format!(
                    "https://player.videasy.org/tv/{tmdb_id}/{s}/{e}?color=22C55E&nextEpisode=true&episodeSelector=true"
                )
            }
            ("vidlink", MediaKind::Movie) => {
                format!(
                    "https://vidlink.pro/movie/{tmdb_id}?primaryColor=22c55e&autoplay={ap_bool}"
                )
            }
            ("vidlink", MediaKind::Tv) => {
                format!(
                    "https://vidlink.pro/tv/{tmdb_id}/{s}/{e}?primaryColor=22c55e&autoplay={ap_bool}"
                )
            }
            ("embed_su", MediaKind::Movie) => {
                format!("https://embed.su/embed/movie/{tmdb_id}")
            }
            ("embed_su", MediaKind::Tv) => {
                format!("https://embed.su/embed/tv/{tmdb_id}/{s}/{e}")
            }
            ("2embed", MediaKind::Movie) => {
                format!("https://www.2embed.cc/embed/{tmdb_id}")
            }
            ("2embed", MediaKind::Tv) => {
                format!("https://www.2embed.cc/embedtv/{tmdb_id}&s={s}&e={e}")
            }
            // Fallback to default vidsrc.sh
            (_, MediaKind::Movie) => {
                format!("https://vidsrc.sh/embed/movie/{tmdb_id}?autoplay={ap}&ds_lang={lang}")
            }
            (_, MediaKind::Tv) => {
                format!(
                    "https://vidsrc.sh/embed/tv/{tmdb_id}/{s}/{e}?autonext=1&autoplay={ap}&ds_lang={lang}"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_urls_for_every_provider() {
        let s = AppSettings::default();
        for p in PROVIDERS {
            let m = s.build_embed_url(p.id, MediaKind::Movie, 550, 1, 1);
            let tv = s.build_embed_url(p.id, MediaKind::Tv, 1396, 2, 5);
            assert!(m.starts_with(&format!("https://{}/", p.domain)), "{p:?}: {m}");
            assert!(tv.starts_with(&format!("https://{}/", p.domain)), "{p:?}: {tv}");
            assert!(is_allowed_external_url(&m));
            assert!(is_allowed_external_url(&tv));
        }
        assert_eq!(find_provider("missing").id, "vidsrc_sh");
    }
}
