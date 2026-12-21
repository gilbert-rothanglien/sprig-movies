use crate::config::TmdbCredentials;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const API_BASE: &str = "https://api.themoviedb.org/3";
pub const IMG_BASE: &str = "https://image.tmdb.org/t/p";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Movie,
    Tv,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Tv => "tv",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Movie => "MOVIE",
            Self::Tv => "SERIES",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: u64,
    pub kind: MediaKind,
    pub title: String,
    pub overview: String,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub release_date: String,
    pub vote_average: f32,
    pub genre_ids: Vec<u32>,
}

impl MediaItem {
    pub fn year(&self) -> &str {
        self.release_date.get(..4).unwrap_or("")
    }

    pub fn key(&self) -> String {
        format!("{}-{}", self.kind.as_str(), self.id)
    }

    pub fn poster_url(&self) -> Option<String> {
        self.poster_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| format!("{IMG_BASE}/w500{p}"))
    }

    pub fn backdrop_url(&self) -> Option<String> {
        self.backdrop_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| format!("{IMG_BASE}/w1280{p}"))
    }
}

#[derive(Clone, Debug)]
pub struct PagedList {
    pub page: u32,
    pub total_pages: u32,
    pub total_results: u32,
    pub items: Vec<MediaItem>,
}

#[derive(Clone, Debug)]
pub struct CastMember {
    pub id: u64,
    pub name: String,
    pub character: String,
    pub profile_path: Option<String>,
}

impl CastMember {
    pub fn profile_url(&self) -> Option<String> {
        self.profile_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| format!("{IMG_BASE}/w185{p}"))
    }
}

#[derive(Clone, Debug)]
pub struct SeasonInfo {
    pub season_number: i32,
    pub name: String,
    pub episode_count: u32,
    pub air_date: String,
}

#[derive(Clone, Debug)]
pub struct EpisodeInfo {
    pub episode_number: i32,
    pub name: String,
    pub overview: String,
    pub still_path: Option<String>,
    pub runtime: Option<u32>,
    pub vote_average: f32,
}

impl EpisodeInfo {
    pub fn still_url(&self) -> Option<String> {
        self.still_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| format!("{IMG_BASE}/w300{p}"))
    }
}

impl SeasonInfo {
    pub fn year(&self) -> &str {
        self.air_date.get(..4).unwrap_or("")
    }
}

#[derive(Clone, Debug)]
pub struct CollectionInfo {
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct PersonDetail {
    pub id: u64,
    pub name: String,
    pub biography: String,
    pub birthday: String,
    pub place_of_birth: String,
    pub known_for_department: String,
    pub profile_path: Option<String>,
    pub credits: Vec<MediaItem>,
}

impl PersonDetail {
    pub fn profile_url(&self) -> Option<String> {
        self.profile_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|p| format!("{IMG_BASE}/w300{p}"))
    }
}

#[derive(Clone, Debug)]
pub struct MediaDetail {
    pub item: MediaItem,
    pub tagline: String,
    pub runtime_minutes: Option<u32>,
    pub number_of_seasons: Option<u32>,
    pub number_of_episodes: Option<u32>,
    pub status: String,
    pub original_language: String,
    pub vote_count: u32,
    pub genres: Vec<String>,
    pub collection: Option<CollectionInfo>,
    pub trailer_key: Option<String>,
    pub cast: Vec<CastMember>,
    pub seasons: Vec<SeasonInfo>,
    pub recommendations: Vec<MediaItem>,
    pub similar: Vec<MediaItem>,
}

#[derive(Clone, Debug)]
pub struct HomeBundle {
    pub trending: Vec<MediaItem>,
    pub popular_movies: Vec<MediaItem>,
    pub top_series: Vec<MediaItem>,
    pub upcoming_movies: Vec<MediaItem>,
}

#[derive(Clone)]
pub struct TmdbClient {
    agent: ureq::Agent,
    creds: TmdbCredentials,
}

impl TmdbClient {
    pub fn new(creds: TmdbCredentials) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(12))
            .timeout(Duration::from_secs(15))
            .build();
        Self { agent, creds }
    }

    fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<T, String> {
        let mut last_err = String::new();
        for attempt in 0..2 {
            let url = format!("{API_BASE}{path}");
            let mut req = self.agent.get(&url);
            if let Some(rat) = &self.creds.read_access_token {
                req = req.set("Authorization", &format!("Bearer {rat}"));
            } else if let Some(api_key) = &self.creds.api_key {
                req = req.query("api_key", api_key);
            }
            req = req.set("Accept", "application/json");
            for &(k, v) in params {
                req = req.query(k, v);
            }
            match req.call() {
                Ok(resp) => {
                    return resp
                        .into_json::<T>()
                        .map_err(|e| format!("Invalid TMDB response: {e}"));
                }
                Err(ureq::Error::Status(code, r)) => {
                    let msg = r.into_string().unwrap_or_default();
                    let short: String = msg.chars().take(120).collect();
                    return Err(format!("TMDB HTTP {code}: {short}"));
                }
                Err(ureq::Error::Transport(t)) => {
                    last_err = format!("Network error: {t}");
                    if attempt == 0 {
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    }
                }
            }
        }
        Err(last_err)
    }

    pub fn home(&self) -> Result<HomeBundle, String> {
        let trending = self
            .get_json::<RawPage>("/trending/all/week", &[("page", "1")])?
            .into_items(None)
            .items;
        let popular_movies = self
            .get_json::<RawPage>("/movie/popular", &[("page", "1")])?
            .into_items(Some(MediaKind::Movie))
            .items;
        let top_series = self
            .get_json::<RawPage>("/tv/top_rated", &[("page", "1")])?
            .into_items(Some(MediaKind::Tv))
            .items;
        let upcoming_movies = self
            .get_json::<RawPage>("/movie/upcoming", &[("page", "1")])?
            .into_items(Some(MediaKind::Movie))
            .items;
        Ok(HomeBundle {
            trending,
            popular_movies,
            top_series,
            upcoming_movies,
        })
    }

    pub fn browse(
        &self,
        kind: MediaKind,
        category: &str,
        genre_id: Option<u32>,
        sort_mode: &str,
        year_filter: &str,
        page: u32,
    ) -> Result<PagedList, String> {
        let page_str = page.max(1).to_string();
        let use_discover = genre_id.is_some() || !year_filter.is_empty() || sort_mode != "default";
        if use_discover {
            let sort = match (kind, sort_mode) {
                (_, "top_rated") => "vote_average.desc",
                (MediaKind::Movie, "newest") => "primary_release_date.desc",
                (MediaKind::Tv, "newest") => "first_air_date.desc",
                (MediaKind::Movie, "default") if category == "top_rated" => "vote_average.desc",
                (MediaKind::Tv, "default") if category == "top_rated" => "vote_average.desc",
                (MediaKind::Movie, "default")
                    if matches!(category, "upcoming" | "now_playing") =>
                {
                    "primary_release_date.desc"
                }
                (MediaKind::Tv, "default")
                    if matches!(category, "airing_today" | "on_the_air") =>
                {
                    "first_air_date.desc"
                }
                _ => "popularity.desc",
            };
            let path = match kind {
                MediaKind::Movie => "/discover/movie",
                MediaKind::Tv => "/discover/tv",
            };
            let mut owned_params: Vec<(&'static str, String)> = vec![
                ("sort_by", sort.to_string()),
                (
                    "vote_count.gte",
                    if sort == "vote_average.desc" {
                        "200"
                    } else {
                        "20"
                    }
                    .to_string(),
                ),
                ("include_adult", "false".to_string()),
                ("page", page_str),
            ];
            if let Some(gid) = genre_id {
                owned_params.push(("with_genres", gid.to_string()));
            }
            let (gte_k, lte_k) = match kind {
                MediaKind::Movie => ("primary_release_date.gte", "primary_release_date.lte"),
                MediaKind::Tv => ("first_air_date.gte", "first_air_date.lte"),
            };
            match year_filter {
                "2026" | "2025" | "2024" => {
                    owned_params.push((gte_k, format!("{year_filter}-01-01")));
                    owned_params.push((lte_k, format!("{year_filter}-12-31")));
                }
                "2020s" => {
                    owned_params.push((gte_k, "2020-01-01".into()));
                    owned_params.push((lte_k, "2029-12-31".into()));
                }
                "2010s" => {
                    owned_params.push((gte_k, "2010-01-01".into()));
                    owned_params.push((lte_k, "2019-12-31".into()));
                }
                "classic" => {
                    owned_params.push((lte_k, "2009-12-31".into()));
                }
                _ => {}
            }
            let borrowed: Vec<(&str, &str)> = owned_params
                .iter()
                .map(|(k, v)| (*k, v.as_str()))
                .collect();
            let raw = self.get_json::<RawPage>(path, &borrowed)?;
            return Ok(raw.into_items(Some(kind)));
        }
        let path = format!("/{}/{category}", kind.as_str());
        let raw = self.get_json::<RawPage>(&path, &[("page", &page_str)])?;
        Ok(raw.into_items(Some(kind)))
    }

    pub fn search(&self, query: &str, page: u32) -> Result<PagedList, String> {
        let page_str = page.max(1).to_string();
        let raw = self.get_json::<RawPage>(
            "/search/multi",
            &[
                ("query", query),
                ("include_adult", "false"),
                ("page", &page_str),
            ],
        )?;
        Ok(raw.into_items(None))
    }

    pub fn detail(&self, kind: MediaKind, id: u64) -> Result<MediaDetail, String> {
        let path = format!("/{}/{id}", kind.as_str());
        let raw = self.get_json::<RawDetail>(
            &path,
            &[("append_to_response", "credits,videos,recommendations,similar")],
        )?;
        Ok(raw.into_detail(kind))
    }

    pub fn person(&self, person_id: u64) -> Result<PersonDetail, String> {
        let path = format!("/person/{person_id}");
        let raw = self.get_json::<RawPerson>(&path, &[("append_to_response", "combined_credits")])?;
        let mut credits: Vec<MediaItem> = raw
            .combined_credits
            .map(|c| {
                c.cast
                    .into_iter()
                    .filter_map(|r| r.into_item(None))
                    .collect()
            })
            .unwrap_or_default();
        // Deduplicate & rank highest-rated popular credits first.
        let mut seen = std::collections::HashSet::new();
        credits.retain(|m| seen.insert((m.kind, m.id)));
        credits.sort_by(|a, b| {
            b.vote_average
                .partial_cmp(&a.vote_average)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        credits.truncate(20);
        Ok(PersonDetail {
            id: raw.id,
            name: raw.name,
            biography: raw.biography,
            birthday: raw.birthday.unwrap_or_default(),
            place_of_birth: raw.place_of_birth.unwrap_or_default(),
            known_for_department: raw.known_for_department,
            profile_path: raw.profile_path,
            credits,
        })
    }

    pub fn season_episodes(&self, tv_id: u64, season: i32) -> Result<Vec<EpisodeInfo>, String> {
        let path = format!("/tv/{tv_id}/season/{}", season.max(1));
        let raw = self.get_json::<RawSeasonDetail>(&path, &[])?;
        Ok(raw
            .episodes
            .into_iter()
            .map(|e| EpisodeInfo {
                episode_number: e.episode_number,
                name: e.name,
                overview: e.overview,
                still_path: e.still_path,
                runtime: e.runtime.filter(|&r| r > 0),
                vote_average: e.vote_average,
            })
            .collect())
    }
}

pub fn movie_genres() -> &'static [(Option<u32>, &'static str)] {
    &[
        (None, "All Genres"),
        (Some(28), "Action"),
        (Some(12), "Adventure"),
        (Some(16), "Animation"),
        (Some(35), "Comedy"),
        (Some(80), "Crime"),
        (Some(18), "Drama"),
        (Some(14), "Fantasy"),
        (Some(27), "Horror"),
        (Some(10749), "Romance"),
        (Some(878), "Sci-Fi"),
        (Some(53), "Thriller"),
    ]
}

pub fn series_genres() -> &'static [(Option<u32>, &'static str)] {
    &[
        (None, "All Genres"),
        (Some(10759), "Action & Adv"),
        (Some(16), "Animation"),
        (Some(35), "Comedy"),
        (Some(80), "Crime"),
        (Some(18), "Drama"),
        (Some(9648), "Mystery"),
        (Some(10765), "Sci-Fi & Fantasy"),
    ]
}

pub fn genre_name(id: u32) -> Option<&'static str> {
    Some(match id {
        28 => "Action",
        12 => "Adventure",
        16 => "Animation",
        35 => "Comedy",
        80 => "Crime",
        99 => "Documentary",
        18 => "Drama",
        10751 => "Family",
        14 => "Fantasy",
        36 => "History",
        27 => "Horror",
        10402 => "Music",
        9648 => "Mystery",
        10749 => "Romance",
        878 => "Sci-Fi",
        53 => "Thriller",
        10752 => "War",
        37 => "Western",
        10759 => "Action & Adv",
        10765 => "Sci-Fi & Fantasy",
        _ => return None,
    })
}

#[derive(Deserialize)]
struct RawPage {
    page: Option<u32>,
    total_pages: Option<u32>,
    total_results: Option<u32>,
    #[serde(default)]
    results: Vec<RawItem>,
}

impl RawPage {
    fn into_items(self, default_kind: Option<MediaKind>) -> PagedList {
        let items = self
            .results
            .into_iter()
            .filter_map(|r| r.into_item(default_kind))
            .collect();
        PagedList {
            page: self.page.unwrap_or(1).max(1),
            total_pages: self.total_pages.unwrap_or(1).clamp(1, 500),
            total_results: self.total_results.unwrap_or(0),
            items,
        }
    }
}

#[derive(Deserialize)]
struct RawItem {
    id: u64,
    media_type: Option<String>,
    title: Option<String>,
    name: Option<String>,
    #[serde(default)]
    overview: String,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    #[serde(default)]
    vote_average: f32,
    #[serde(default)]
    genre_ids: Vec<u32>,
}

impl RawItem {
    fn into_item(self, default_kind: Option<MediaKind>) -> Option<MediaItem> {
        let kind = match self.media_type.as_deref() {
            Some("movie") => MediaKind::Movie,
            Some("tv") => MediaKind::Tv,
            Some(_) => return None, // skip "person" in multi search
            None => default_kind?,
        };
        let title = self
            .title
            .or(self.name)
            .filter(|s| !s.trim().is_empty())?;
        let release_date = self.release_date.or(self.first_air_date).unwrap_or_default();
        Some(MediaItem {
            id: self.id,
            kind,
            title,
            overview: self.overview,
            poster_path: self.poster_path,
            backdrop_path: self.backdrop_path,
            release_date,
            vote_average: self.vote_average,
            genre_ids: self.genre_ids,
        })
    }
}

#[derive(Deserialize)]
struct RawGenre {
    name: String,
}

#[derive(Deserialize)]
struct RawCast {
    #[serde(default)]
    id: u64,
    name: String,
    #[serde(default)]
    character: String,
    profile_path: Option<String>,
}

#[derive(Deserialize)]
struct RawCollection {
    name: String,
}

#[derive(Deserialize)]
struct RawCombinedCredits {
    #[serde(default)]
    cast: Vec<RawItem>,
}

#[derive(Deserialize)]
struct RawPerson {
    id: u64,
    name: String,
    #[serde(default)]
    biography: String,
    birthday: Option<String>,
    place_of_birth: Option<String>,
    #[serde(default)]
    known_for_department: String,
    profile_path: Option<String>,
    combined_credits: Option<RawCombinedCredits>,
}

#[derive(Deserialize)]
struct RawCredits {
    #[serde(default)]
    cast: Vec<RawCast>,
}

#[derive(Deserialize)]
struct RawVideo {
    key: String,
    site: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    official: bool,
}

#[derive(Deserialize)]
struct RawVideos {
    #[serde(default)]
    results: Vec<RawVideo>,
}

#[derive(Deserialize)]
struct RawSeason {
    season_number: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    episode_count: u32,
    air_date: Option<String>,
}

#[derive(Deserialize)]
struct RawEpisode {
    episode_number: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    overview: String,
    still_path: Option<String>,
    runtime: Option<u32>,
    #[serde(default)]
    vote_average: f32,
}

#[derive(Deserialize)]
struct RawSeasonDetail {
    #[serde(default)]
    episodes: Vec<RawEpisode>,
}

#[derive(Deserialize)]
struct RawDetail {
    id: u64,
    title: Option<String>,
    name: Option<String>,
    #[serde(default)]
    overview: String,
    #[serde(default)]
    tagline: String,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    runtime: Option<u32>,
    #[serde(default)]
    episode_run_time: Vec<u32>,
    number_of_seasons: Option<u32>,
    number_of_episodes: Option<u32>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    original_language: String,
    #[serde(default)]
    vote_average: f32,
    #[serde(default)]
    vote_count: u32,
    #[serde(default)]
    genres: Vec<RawGenre>,
    belongs_to_collection: Option<RawCollection>,
    credits: Option<RawCredits>,
    videos: Option<RawVideos>,
    #[serde(default)]
    seasons: Vec<RawSeason>,
    recommendations: Option<RawPage>,
    similar: Option<RawPage>,
}

impl RawDetail {
    fn into_detail(self, kind: MediaKind) -> MediaDetail {
        let title = self
            .title
            .or(self.name)
            .unwrap_or_else(|| "Untitled".into());
        let release_date = self.release_date.or(self.first_air_date).unwrap_or_default();
        let runtime_minutes = self
            .runtime
            .filter(|&r| r > 0)
            .or_else(|| self.episode_run_time.first().copied().filter(|&r| r > 0));
        let trailer_key = self.videos.and_then(|v| {
            let mut yt: Vec<_> = v
                .results
                .into_iter()
                .filter(|vid| vid.site.eq_ignore_ascii_case("YouTube"))
                .collect();
            yt.sort_by_key(|vid| {
                let is_trailer = vid.kind.eq_ignore_ascii_case("Trailer");
                let is_teaser = vid.kind.eq_ignore_ascii_case("Teaser");
                (!is_trailer, !vid.official, !is_teaser)
            });
            yt.into_iter().next().map(|vid| vid.key)
        });
        let cast = self
            .credits
            .map(|c| {
                c.cast
                    .into_iter()
                    .take(6)
                    .map(|m| CastMember {
                        id: m.id,
                        name: m.name,
                        character: m.character,
                        profile_path: m.profile_path,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let seasons = self
            .seasons
            .into_iter()
            .filter(|s| s.season_number >= 1)
            .take(24)
            .map(|s| SeasonInfo {
                season_number: s.season_number,
                name: s.name,
                episode_count: s.episode_count,
                air_date: s.air_date.unwrap_or_default(),
            })
            .collect();
        let recommendations = self
            .recommendations
            .map(|r| r.into_items(Some(kind)).items.into_iter().take(5).collect())
            .unwrap_or_default();
        let similar = self
            .similar
            .map(|r| r.into_items(Some(kind)).items.into_iter().take(5).collect())
            .unwrap_or_default();
        let collection = self.belongs_to_collection.map(|c| CollectionInfo {
            name: c.name,
        });
        MediaDetail {
            item: MediaItem {
                id: self.id,
                kind,
                title,
                overview: self.overview,
                poster_path: self.poster_path,
                backdrop_path: self.backdrop_path,
                release_date,
                vote_average: self.vote_average,
                genre_ids: Vec::new(),
            },
            tagline: self.tagline,
            runtime_minutes,
            number_of_seasons: self.number_of_seasons,
            number_of_episodes: self.number_of_episodes,
            status: self.status,
            original_language: self.original_language.to_ascii_uppercase(),
            vote_count: self.vote_count,
            genres: self.genres.into_iter().map(|g| g.name).collect(),
            collection,
            trailer_key,
            cast,
            seasons,
            recommendations,
            similar,
        }
    }
}
