use std::{fs, path::PathBuf};

#[derive(Clone, Debug)]
pub struct TmdbCredentials {
    pub read_access_token: Option<String>,
    pub api_key: Option<String>,
}

impl TmdbCredentials {
    /// Load TMDB credentials strictly from user-pasted Settings values.
    /// Keys are never embedded in the binary or auto-loaded from `.env` / environment variables.
    pub fn load_with_override(rat_override: &str, api_override: &str) -> Option<Self> {
        let rat = (!rat_override.trim().is_empty()).then(|| rat_override.trim().to_string());
        let api = (!api_override.trim().is_empty()).then(|| api_override.trim().to_string());
        if rat.is_none() && api.is_none() {
            return None;
        }
        Some(Self {
            read_access_token: rat,
            api_key: api,
        })
    }

    pub fn source_label(rat_override: &str, api_override: &str) -> &'static str {
        let has_rat = !rat_override.trim().is_empty();
        let has_api = !api_override.trim().is_empty();
        match (has_rat, has_api) {
            (true, true) => "Token & API key saved locally",
            (true, false) => "Read Access Token saved locally",
            (false, true) => "API key saved locally",
            (false, false) => "Not configured — paste below",
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("SprigMovies");
    let _ = fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_only_from_explicit_settings_values() {
        assert!(TmdbCredentials::load_with_override("", "   ").is_none());
        assert_eq!(
            TmdbCredentials::source_label("", ""),
            "Not configured — paste below"
        );

        let token_only = TmdbCredentials::load_with_override("  my_token  ", "").unwrap();
        assert_eq!(token_only.read_access_token.as_deref(), Some("my_token"));
        assert_eq!(token_only.api_key, None);
        assert_eq!(
            TmdbCredentials::source_label("my_token", ""),
            "Read Access Token saved locally"
        );

        let key_only = TmdbCredentials::load_with_override("", "  my_key  ").unwrap();
        assert_eq!(key_only.read_access_token, None);
        assert_eq!(key_only.api_key.as_deref(), Some("my_key"));
        assert_eq!(
            TmdbCredentials::source_label("", "my_key"),
            "API key saved locally"
        );

        assert_eq!(
            TmdbCredentials::source_label("t", "k"),
            "Token & API key saved locally"
        );
    }
}
