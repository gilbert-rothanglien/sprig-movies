#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod history;
mod images;
mod player;
mod render_fx;
mod settings;
mod tmdb;
mod watchlist;
mod win_helpers;
mod window_chrome;

use config::TmdbCredentials;
use history::WatchHistory;
use images::{ImageStore, ImgKind};
use player::EmbeddedPlayer;
use render_fx::{
    ACCENT, ACCENT_HOVER, ACCENT_INK, BG_ACTIVE, BG_DARK, BG_SURFACE, BG_SURFACE_HOVER, BORDER,
    INK, INK_SOFT, detail_buttons, draw_brand_mark, draw_button, draw_cast_card, draw_detail_hero,
    draw_episode_card, draw_etched_rim, draw_home_hero, draw_person_hero, draw_poster_card,
    draw_poster_card_with_badge, draw_provider_card, draw_scrollbar, draw_setup_modal,
    draw_text_input, draw_toast, hero_buttons, scrollbar_geom, setup_modal_geom,
};
use settings::{
    AppSettings, PROVIDERS, SUB_LANGS, find_provider, is_allowed_external_url, next_provider_id,
    probe_provider,
};
use sprig_native::{
    graphics::{Box2, Graphics},
    host::Application,
    viewer::{Click, Page, Viewer},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tmdb::{
    EpisodeInfo, HomeBundle, MediaDetail, MediaItem, MediaKind, PagedList, PersonDetail,
    TmdbClient, movie_genres, series_genres,
};
use watchlist::Watchlist;
use windows::core::{HSTRING, Result as WinResult};

include!(concat!(env!("OUT_DIR"), "/ui.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayMode {
    Main,
    Trailer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlayerTarget {
    kind: MediaKind,
    id: u64,
    title: String,
    mode: PlayMode,
    provider_id: String,
    season: i32,
    episode: i32,
    max_seasons: i32,
    episode_counts: Vec<(i32, i32)>,
    trailer_key: Option<String>,
}

impl PlayerTarget {
    fn from_detail(
        d: &MediaDetail,
        mode: PlayMode,
        provider_id: &str,
        season: i32,
        episode: i32,
    ) -> Self {
        let max_seasons = d
            .seasons
            .iter()
            .map(|s| s.season_number)
            .max()
            .unwrap_or(1)
            .max(1);
        let episode_counts = d
            .seasons
            .iter()
            .map(|s| (s.season_number, s.episode_count as i32))
            .collect();
        Self {
            kind: d.item.kind,
            id: d.item.id,
            title: d.item.title.clone(),
            mode,
            provider_id: provider_id.to_string(),
            season: season.max(1),
            episode: episode.max(1),
            max_seasons,
            episode_counts,
            trailer_key: d.trailer_key.clone(),
        }
    }

    fn current_max_episode(&self) -> Option<i32> {
        self.episode_counts
            .iter()
            .find(|(s, _)| *s == self.season)
            .map(|(_, c)| *c)
            .filter(|&c| c > 0)
    }

    fn embed_url(&self, settings: &AppSettings) -> String {
        match self.mode {
            PlayMode::Trailer => {
                if let Some(key) = &self.trailer_key {
                    EmbeddedPlayer::trailer_url(key)
                } else {
                    settings.build_embed_url(
                        &self.provider_id,
                        self.kind,
                        self.id,
                        self.season,
                        self.episode,
                    )
                }
            }
            PlayMode::Main => settings.build_embed_url(
                &self.provider_id,
                self.kind,
                self.id,
                self.season,
                self.episode,
            ),
        }
    }

    fn external_url(&self, settings: &AppSettings) -> String {
        match self.mode {
            PlayMode::Trailer => {
                if let Some(key) = &self.trailer_key {
                    format!("https://www.youtube.com/watch?v={key}")
                } else {
                    settings.build_embed_url(
                        &self.provider_id,
                        self.kind,
                        self.id,
                        self.season,
                        self.episode,
                    )
                }
            }
            PlayMode::Main => settings.build_embed_url(
                &self.provider_id,
                self.kind,
                self.id,
                self.season,
                self.episode,
            ),
        }
    }

    fn badge(&self) -> String {
        match self.mode {
            PlayMode::Trailer => "TRAILER".into(),
            PlayMode::Main => match self.kind {
                MediaKind::Movie => "MOVIE".into(),
                MediaKind::Tv => format!("S{:02} · E{:02}", self.season, self.episode),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Route {
    Home,
    Movies,
    Series,
    Search,
    Watchlist,
    Settings,
    Details(MediaKind, u64),
    Person(u64),
    Player(PlayerTarget),
}

const SORT_OPTIONS: &[(&str, &str)] = &[
    ("default", "Default"),
    ("top_rated", "Top Rated"),
    ("newest", "Newest"),
];

const YEAR_OPTIONS: &[(&str, &str)] = &[
    ("", "All Years"),
    ("2026", "2026"),
    ("2025", "2025"),
    ("2024", "2024"),
    ("2020s", "2020s"),
    ("2010s", "2010s"),
    ("classic", "Classic"),
];

enum ApiReply {
    Home(Result<HomeBundle, String>),
    Browse {
        route: Route,
        res: Result<PagedList, String>,
    },
    Detail(Result<MediaDetail, String>),
    Person(Result<PersonDetail, String>),
    SeasonEpisodes {
        tv_id: u64,
        season: i32,
        res: Result<Vec<EpisodeInfo>, String>,
    },
    ServerPing {
        provider_id: &'static str,
        res: Result<u128, String>,
    },
}

struct ApiEvent {
    seq: u64,
    reply: ApiReply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveInput {
    None,
    Search,
    SettingsRat,
    SettingsApi,
    ModalRat,
    ModalApi,
}

#[derive(Default)]
struct FieldState {
    sel: win_helpers::TextSelection,
    last_click: Option<(Instant, f32)>,
    char_xs: RefCell<Vec<f32>>,
    scroll_x: Cell<f32>,
}

fn mask_key(raw: &str, reveal: bool) -> String {
    if reveal {
        raw.to_string()
    } else {
        "•".repeat(raw.chars().count())
    }
}

struct SprigMovies {
    ui: Viewer,
    state: SprigState,
    player: RefCell<EmbeddedPlayer>,
    client: Option<TmdbClient>,
    images: ImageStore,
    watchlist: Watchlist,
    watch_history: WatchHistory,
    settings: AppSettings,
    route: Route,
    history: Vec<Route>,
    home: Option<HomeBundle>,
    hero_index: usize,
    movie_cat: &'static str,
    movie_genre: Option<u32>,
    movie_sort: &'static str,
    movie_year: &'static str,
    series_cat: &'static str,
    series_genre: Option<u32>,
    series_sort: &'static str,
    series_year: &'static str,
    search_filter: &'static str,
    watch_filter: &'static str,
    submitted_query: String,
    browse: PagedList,
    detail: Option<MediaDetail>,
    person: Option<PersonDetail>,
    selected_season: i32,
    season_cache: HashMap<(u64, i32), Vec<EpisodeInfo>>,
    episodes_loading: bool,
    server_pings: HashMap<&'static str, Result<u128, String>>,
    ping_pending: usize,
    loading: bool,
    notice: String,
    toast: Option<(String, f32)>,
    search_debounce: Option<f32>,
    hovered_id: Option<String>,
    req_seq: u64,
    ep_req_seq: u64,
    caret_timer: f32,
    input_sel: win_helpers::TextSelection,
    selecting_input: bool,
    last_input_click: Option<(Instant, f32)>,
    query_char_xs: RefCell<Vec<f32>>,
    active_input: ActiveInput,
    selecting_field: ActiveInput,
    rat_draft: String,
    api_draft: String,
    show_rat: bool,
    show_api: bool,
    rat_field: FieldState,
    api_field: FieldState,
    setup_modal_open: bool,
    api_tx: mpsc::Sender<ApiEvent>,
    api_rx: mpsc::Receiver<ApiEvent>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    last_h: f32,
    last_w: f32,
    page_h: f32,
    scroll_y: f32,
    scrollbar_hover: bool,
    scrollbar_thumb_hot: bool,
    scrollbar_drag: Option<f32>,
}

impl SprigMovies {
    fn new() -> Self {
        let (api_tx, api_rx) = mpsc::channel();
        let settings = AppSettings::load();
        let creds = TmdbCredentials::load_with_override(
            &settings.tmdb_rat_override,
            &settings.tmdb_api_override,
        );
        let client = creds.map(TmdbClient::new);
        let notice = if client.is_none() {
            "No TMDB key configured. Open Settings to paste your TMDB Read Access Token or API Key.".to_string()
        } else {
            String::new()
        };
        let setup_modal_open = client.is_none();
        let rat_draft = settings.tmdb_rat_override.clone();
        let api_draft = settings.tmdb_api_override.clone();
        let player = EmbeddedPlayer::new(settings.block_popups, settings.block_ads);
        let mut app = Self {
            ui: sprig_viewer(),
            state: SprigState::default(),
            player: RefCell::new(player),
            client,
            images: ImageStore::new(),
            watchlist: Watchlist::load(),
            watch_history: WatchHistory::load(),
            settings,
            route: Route::Home,
            history: Vec::new(),
            home: None,
            hero_index: 0,
            movie_cat: "popular",
            movie_genre: None,
            movie_sort: "default",
            movie_year: "",
            series_cat: "popular",
            series_genre: None,
            series_sort: "default",
            series_year: "",
            search_filter: "all",
            watch_filter: "all",
            submitted_query: String::new(),
            browse: PagedList {
                page: 1,
                total_pages: 1,
                total_results: 0,
                items: Vec::new(),
            },
            detail: None,
            person: None,
            selected_season: 1,
            season_cache: HashMap::new(),
            episodes_loading: false,
            server_pings: HashMap::new(),
            ping_pending: 0,
            loading: false,
            notice,
            toast: None,
            search_debounce: None,
            hovered_id: None,
            req_seq: 0,
            ep_req_seq: 0,
            caret_timer: 0.,
            input_sel: win_helpers::TextSelection::default(),
            selecting_input: false,
            last_input_click: None,
            query_char_xs: RefCell::new(vec![0.]),
            active_input: if setup_modal_open {
                ActiveInput::ModalRat
            } else {
                ActiveInput::None
            },
            selecting_field: ActiveInput::None,
            rat_draft,
            api_draft,
            show_rat: false,
            show_api: false,
            rat_field: FieldState::default(),
            api_field: FieldState::default(),
            setup_modal_open,
            api_tx,
            api_rx,
            wake: None,
            last_h: 700.,
            last_w: 1040.,
            page_h: 700.,
            scroll_y: 0.,
            scrollbar_hover: false,
            scrollbar_thumb_hot: false,
            scrollbar_drag: None,
        };
        app.refresh_state();
        app
    }

    fn hero_items(&self) -> &[MediaItem] {
        match &self.home {
            Some(h) if !h.trending.is_empty() => {
                let n = h.trending.len().min(5);
                &h.trending[..n]
            }
            _ => &[],
        }
    }

    fn current_hero(&self) -> Option<&MediaItem> {
        let items = self.hero_items();
        if items.is_empty() {
            None
        } else {
            Some(&items[self.hero_index % items.len()])
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.req_seq = self.req_seq.wrapping_add(1);
        self.req_seq
    }

    fn request_home(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let seq = self.next_seq();
        self.loading = true;
        self.notice = "Loading home showcase from TMDB…".into();
        let tx = self.api_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let reply = ApiReply::Home(client.home());
            let _ = tx.send(ApiEvent { seq, reply });
            if let Some(w) = wake {
                w();
            }
        });
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 3.0));
        self.ui.invalidate();
    }

    fn reload_tmdb_client(&mut self) {
        let creds = TmdbCredentials::load_with_override(
            &self.settings.tmdb_rat_override,
            &self.settings.tmdb_api_override,
        );
        self.client = creds.map(TmdbClient::new);
        if self.client.is_none() {
            self.notice = "No TMDB key configured. Open Settings to paste your TMDB Read Access Token or API Key.".to_string();
        } else if self.home.is_none() {
            self.request_home();
        } else {
            self.notice.clear();
        }
    }

    fn request_browse(&mut self, route: Route, page: u32) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let seq = self.next_seq();
        self.loading = true;
        self.notice = match &route {
            Route::Search => format!("Searching TMDB for \"{}\"…", self.submitted_query),
            Route::Movies => "Loading movies…".into(),
            Route::Series => "Loading series…".into(),
            _ => String::new(),
        };
        let movie_cat = self.movie_cat;
        let movie_genre = self.movie_genre;
        let movie_sort = self.movie_sort;
        let movie_year = self.movie_year;
        let series_cat = self.series_cat;
        let series_genre = self.series_genre;
        let series_sort = self.series_sort;
        let series_year = self.series_year;
        let query = self.submitted_query.clone();
        let tx = self.api_tx.clone();
        let wake = self.wake.clone();
        let route_clone = route.clone();
        std::thread::spawn(move || {
            let res = match route_clone {
                Route::Movies => client.browse(
                    MediaKind::Movie,
                    movie_cat,
                    movie_genre,
                    movie_sort,
                    movie_year,
                    page,
                ),
                Route::Series => client.browse(
                    MediaKind::Tv,
                    series_cat,
                    series_genre,
                    series_sort,
                    series_year,
                    page,
                ),
                Route::Search => client.search(&query, page),
                _ => return,
            };
            let _ = tx.send(ApiEvent {
                seq,
                reply: ApiReply::Browse { route, res },
            });
            if let Some(w) = wake {
                w();
            }
        });
    }

    fn request_person(&mut self, person_id: u64) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let seq = self.next_seq();
        self.loading = true;
        self.person = None;
        self.notice = "Loading actor profile…".into();
        let tx = self.api_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let res = client.person(person_id);
            let _ = tx.send(ApiEvent {
                seq,
                reply: ApiReply::Person(res),
            });
            if let Some(w) = wake {
                w();
            }
        });
    }

    fn request_season_episodes(&mut self, tv_id: u64, season: i32) {
        if self.season_cache.contains_key(&(tv_id, season)) {
            self.episodes_loading = false;
            self.queue_visible_images();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.ep_req_seq = self.ep_req_seq.wrapping_add(1);
        let seq = self.ep_req_seq;
        self.episodes_loading = true;
        let tx = self.api_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let res = client.season_episodes(tv_id, season);
            let _ = tx.send(ApiEvent {
                seq,
                reply: ApiReply::SeasonEpisodes { tv_id, season, res },
            });
            if let Some(w) = wake {
                w();
            }
        });
    }

    fn current_episodes(&self) -> &[EpisodeInfo] {
        if let Some(d) = &self.detail
            && d.item.kind == MediaKind::Tv
            && let Some(eps) = self.season_cache.get(&(d.item.id, self.selected_season))
        {
            return eps;
        }
        &[]
    }

    fn request_detail(&mut self, kind: MediaKind, id: u64) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let seq = self.next_seq();
        self.loading = true;
        self.detail = None;
        self.selected_season = 1;
        self.episodes_loading = false;
        self.notice = "Loading details…".into();
        let tx = self.api_tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let res = client.detail(kind, id);
            let _ = tx.send(ApiEvent {
                seq,
                reply: ApiReply::Detail(res),
            });
            if let Some(w) = wake {
                w();
            }
        });
    }

    fn navigate_to(&mut self, next: Route, push_history: bool, page: Option<&Page>) {
        let leaving_player =
            matches!(self.route, Route::Player(_)) && !matches!(next, Route::Player(_));
        if leaving_player {
            self.player.borrow_mut().hide();
        }
        if push_history && self.route != next {
            self.history.push(self.route.clone());
            if self.history.len() > 24 {
                self.history.remove(0);
            }
        }
        self.route = next.clone();
        self.hovered_id = None;
        if let Some(p) = page {
            self.ui.scroll_by(p, self.last_h, 1_000_000.);
            self.scroll_y = 0.;
        }
        match next {
            Route::Home => {
                if self.home.is_none() {
                    self.request_home();
                } else {
                    self.notice.clear();
                }
            }
            Route::Movies => self.request_browse(Route::Movies, 1),
            Route::Series => self.request_browse(Route::Series, 1),
            Route::Watchlist | Route::Settings => {
                self.loading = false;
                self.notice.clear();
            }
            Route::Search => {
                if !self.submitted_query.is_empty() {
                    self.request_browse(Route::Search, 1);
                }
            }
            Route::Details(kind, id) => {
                // Only refetch if we don't already have this exact detail loaded (instant back from Player!).
                if self.detail.as_ref().is_none_or(|d| d.item.kind != kind || d.item.id != id) {
                    self.request_detail(kind, id);
                } else {
                    self.notice.clear();
                }
            }
            Route::Person(pid) => {
                if self.person.as_ref().is_none_or(|p| p.id != pid) {
                    self.request_person(pid);
                } else {
                    self.notice.clear();
                }
            }
            Route::Player(target) => {
                self.loading = false;
                self.notice.clear();
                let url = target.embed_url(&self.settings);
                let wake = self.wake.clone();
                self.player.borrow_mut().show_url(url, wake);
            }
        }
        self.queue_visible_images();
        self.refresh_state();
        self.ui.invalidate();
    }

    fn open_player(&mut self, target: PlayerTarget, page: Option<&Page>) {
        self.navigate_to(Route::Player(target), true, page);
    }

    fn open_item(&mut self, item: &MediaItem, page: Option<&Page>) {
        self.navigate_to(Route::Details(item.kind, item.id), true, page);
    }

    fn filtered_browse_items(&self) -> Vec<MediaItem> {
        match self.route {
            Route::Watchlist => self
                .watchlist
                .items
                .iter()
                .filter(|m| match self.watch_filter {
                    "movie" => m.kind == MediaKind::Movie,
                    "tv" => m.kind == MediaKind::Tv,
                    _ => true,
                })
                .take(20)
                .cloned()
                .collect(),
            Route::Search => self
                .browse
                .items
                .iter()
                .filter(|m| match self.search_filter {
                    "movie" => m.kind == MediaKind::Movie,
                    "tv" => m.kind == MediaKind::Tv,
                    _ => true,
                })
                .take(20)
                .cloned()
                .collect(),
            _ => self.browse.items.iter().take(20).cloned().collect(),
        }
    }

    fn queue_item_poster(&mut self, item: &MediaItem, high: bool) {
        if let Some(url) = item.poster_url() {
            let key = format!("p:{}", item.key());
            self.images.request(key, url, ImgKind::Poster, high);
        }
    }

    fn queue_visible_images(&mut self) {
        match self.route {
            Route::Home => {
                if let Some(hero) = self.current_hero().cloned()
                    && let Some(url) = hero.backdrop_url().or_else(|| hero.poster_url())
                {
                    let key = format!("hb:{}", hero.key());
                    self.images.request(key, url, ImgKind::HeroBackdrop, true);
                }
                let recent: Vec<MediaItem> = self
                    .watch_history
                    .recent
                    .iter()
                    .take(5)
                    .map(|e| e.item.clone())
                    .collect();
                for item in &recent {
                    self.queue_item_poster(item, true);
                }
                if let Some(home) = self.home.clone() {
                    for item in home.trending.iter().take(5) {
                        self.queue_item_poster(item, true);
                    }
                    for item in home.popular_movies.iter().take(5) {
                        self.queue_item_poster(item, false);
                    }
                    for item in home.top_series.iter().take(5) {
                        self.queue_item_poster(item, false);
                    }
                    for item in home.upcoming_movies.iter().take(5) {
                        self.queue_item_poster(item, false);
                    }
                }
            }
            Route::Settings => {}
            Route::Movies | Route::Series | Route::Search | Route::Watchlist => {
                for item in self.filtered_browse_items() {
                    self.queue_item_poster(&item, false);
                }
            }
            Route::Details(_, _) | Route::Player(_) => {
                if let Some(d) = self.detail.clone() {
                    if let Some(url) = d.item.backdrop_url() {
                        let key = format!("db:{}", d.item.key());
                        self.images.request(key, url, ImgKind::DetailBackdrop, true);
                    }
                    if let Some(url) = d.item.poster_url() {
                        let key = format!("dp:{}", d.item.key());
                        self.images.request(key, url, ImgKind::DetailPoster, true);
                    }
                    for (i, c) in d.cast.iter().enumerate() {
                        if let Some(url) = c.profile_url() {
                            let key = format!("av:{}:{i}", d.item.key());
                            self.images.request(key, url, ImgKind::Avatar, false);
                        }
                    }
                    for rec in &d.recommendations {
                        self.queue_item_poster(rec, false);
                    }
                    for sim in &d.similar {
                        self.queue_item_poster(sim, false);
                    }
                    if d.item.kind == MediaKind::Tv
                        && let Some(eps) = self.season_cache.get(&(d.item.id, self.selected_season))
                    {
                        for ep in eps.iter().take(36) {
                            if let Some(url) = ep.still_url() {
                                let key = format!("ep:{}:{}:{}", d.item.id, self.selected_season, ep.episode_number);
                                self.images.request(key, url, ImgKind::EpisodeStill, false);
                            }
                        }
                    }
                }
            }
            Route::Person(_) => {
                if let Some(p) = self.person.clone() {
                    if let Some(url) = p.profile_url() {
                        self.images
                            .request(format!("per:{}", p.id), url, ImgKind::Avatar, true);
                    }
                    for item in &p.credits {
                        self.queue_item_poster(item, false);
                    }
                }
            }
        }
    }

    fn refresh_state(&mut self) {
        let browse_count = if matches!(
            self.route,
            Route::Movies | Route::Series | Route::Search | Route::Watchlist
        ) {
            self.filtered_browse_items().len()
        } else {
            0
        };
        let s = &mut self.state;
        s.has_notice = !self.notice.is_empty();
        s.needs_tmdb_key = self.client.is_none() && self.route != Route::Settings;
        s.notice = self.notice.clone();

        s.show_home = self.route == Route::Home;
        s.show_browse = matches!(
            self.route,
            Route::Movies | Route::Series | Route::Search | Route::Watchlist
        );
        s.show_details = matches!(self.route, Route::Details(_, _));
        s.show_person = matches!(self.route, Route::Person(_));
        s.show_player = matches!(self.route, Route::Player(_));
        s.show_settings = self.route == Route::Settings;

        if s.show_person {
            if let Some(p) = &self.person {
                s.person_crumb = format!("Cast  /  {}", p.name);
                s.has_person_credits = !p.credits.is_empty();
                s.person_credits_meta = format!("{} titles", p.credits.len());
                s.person_credits = p
                    .credits
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (format!("pc-{i}"), String::new()))
                    .collect();
            } else {
                s.person_crumb = "Cast".into();
                s.has_person_credits = false;
                s.person_credits.clear();
            }
        }

        if s.show_settings {
            let p = find_provider(&self.settings.provider_id);
            s.active_provider_meta = if self.ping_pending > 0 {
                format!("Testing servers… ({} left)", self.ping_pending)
            } else {
                format!("Active: {} ({})", p.name, p.domain)
            };
            s.provider_items = PROVIDERS
                .iter()
                .map(|prov| (format!("prov-{}", prov.id), String::new()))
                .collect();
            s.sub_lang_items = SUB_LANGS
                .iter()
                .map(|(code, _)| (format!("lang-{code}"), String::new()))
                .collect();
            s.tmdb_source_meta = TmdbCredentials::source_label(
                &self.settings.tmdb_rat_override,
                &self.settings.tmdb_api_override,
            )
            .into();
            s.cache_meta = self.images.disk_cache_summary();
            s.data_dir_label = config::app_data_dir().to_string_lossy().into_owned();
        }

        // Embedded Theater Player
        if let Route::Player(ref target) = self.route {
            s.player_badge = target.badge();
            s.player_title = target.title.clone();
            s.player_is_tv = target.kind == MediaKind::Tv && target.mode == PlayMode::Main;
            s.player_has_switch = target.trailer_key.is_some();
            let shield_on = self.settings.block_popups || self.settings.block_ads;
            s.has_shield_badge = shield_on;
            let blocked = self.player.borrow().blocked_count();
            s.shield_label = if blocked > 0 {
                format!("Shield · {blocked} blocked")
            } else {
                "Shield Active".into()
            };
            let err = self.player.borrow().error();
            let ready = self.player.borrow().is_ready();
            s.player_status = if let Some(e) = err {
                format!("Embedded player error: {e} — click Browser ↗ to open externally.")
            } else if ready {
                "Loading stream inside embedded player…".into()
            } else {
                "Starting embedded WebView2 player…".into()
            };
        }

        // Home
        if s.show_home {
            let cw_len = self.watch_history.recent.len().min(5);
            s.has_continue = cw_len > 0;
            s.continue_items = (0..cw_len)
                .map(|i| (format!("cw-{i}"), String::new()))
                .collect();
            let make_slots = |items: &[MediaItem], prefix: &str| {
                items
                    .iter()
                    .take(5)
                    .enumerate()
                    .map(|(i, _)| (format!("{prefix}-{i}"), String::new()))
                    .collect()
            };
            if let Some(h) = &self.home {
                s.home_trending = make_slots(&h.trending, "ht");
                s.home_movies = make_slots(&h.popular_movies, "hm");
                s.home_series = make_slots(&h.top_series, "hs");
                s.home_upcoming = make_slots(&h.upcoming_movies, "hu");
            } else {
                s.home_trending.clear();
                s.home_movies.clear();
                s.home_series.clear();
                s.home_upcoming.clear();
            }
        }

        // Browse / Search / Watchlist
        if s.show_browse {
            match self.route {
                Route::Movies => {
                    s.browse_title = "Movies".into();
                    s.browse_subtitle = match self.movie_genre {
                        Some(gid) => format!(
                            "Filtered by {} · {} results",
                            tmdb::genre_name(gid).unwrap_or("Genre"),
                            self.browse.total_results
                        ),
                        None => "Discover popular, now playing, top rated, and upcoming films".into(),
                    };
                    s.categories = vec![
                        ("cat-popular".into(), String::new()),
                        ("cat-now_playing".into(), String::new()),
                        ("cat-top_rated".into(), String::new()),
                        ("cat-upcoming".into(), String::new()),
                    ];
                    s.has_genres = true;
                    s.has_sort = true;
                    s.sort_items = SORT_OPTIONS
                        .iter()
                        .map(|(k, _)| (format!("srt-{k}"), String::new()))
                        .collect();
                    s.year_items = YEAR_OPTIONS
                        .iter()
                        .map(|(k, _)| {
                            let id = if k.is_empty() { "all" } else { k };
                            (format!("yr-{id}"), String::new())
                        })
                        .collect();
                    s.genres = movie_genres()
                        .iter()
                        .map(|&(id, _)| {
                            let k = id
                                .map(|n| format!("gen-{n}"))
                                .unwrap_or_else(|| "gen-all".into());
                            (k, String::new())
                        })
                        .collect();
                }
                Route::Series => {
                    s.browse_title = "Series".into();
                    s.browse_subtitle = match self.series_genre {
                        Some(gid) => format!(
                            "Filtered by {} · {} results",
                            tmdb::genre_name(gid).unwrap_or("Genre"),
                            self.browse.total_results
                        ),
                        None => "Explore trending TV shows, airing today, and top rated series".into(),
                    };
                    s.categories = vec![
                        ("cat-popular".into(), String::new()),
                        ("cat-airing_today".into(), String::new()),
                        ("cat-on_the_air".into(), String::new()),
                        ("cat-top_rated".into(), String::new()),
                    ];
                    s.has_genres = true;
                    s.has_sort = true;
                    s.sort_items = SORT_OPTIONS
                        .iter()
                        .map(|(k, _)| (format!("srt-{k}"), String::new()))
                        .collect();
                    s.year_items = YEAR_OPTIONS
                        .iter()
                        .map(|(k, _)| {
                            let id = if k.is_empty() { "all" } else { k };
                            (format!("yr-{id}"), String::new())
                        })
                        .collect();
                    s.genres = series_genres()
                        .iter()
                        .map(|&(id, _)| {
                            let k = id
                                .map(|n| format!("gen-{n}"))
                                .unwrap_or_else(|| "gen-all".into());
                            (k, String::new())
                        })
                        .collect();
                }
                Route::Search => {
                    s.browse_title = format!("Search: \"{}\"", self.submitted_query);
                    s.browse_subtitle = format!("{} matches across movies & series", self.browse.total_results);
                    s.categories = vec![
                        ("cat-all".into(), String::new()),
                        ("cat-movie".into(), String::new()),
                        ("cat-tv".into(), String::new()),
                    ];
                    s.has_genres = false;
                    s.has_sort = false;
                    s.genres.clear();
                    s.sort_items.clear();
                    s.year_items.clear();
                }
                Route::Watchlist => {
                    s.browse_title = "My Watchlist".into();
                    s.browse_subtitle = format!(
                        "{} saved title{} stored locally on this device",
                        self.watchlist.items.len(),
                        if self.watchlist.items.len() == 1 { "" } else { "s" }
                    );
                    s.categories = vec![
                        ("cat-all".into(), String::new()),
                        ("cat-movie".into(), String::new()),
                        ("cat-tv".into(), String::new()),
                    ];
                    s.has_genres = false;
                    s.has_sort = false;
                    s.genres.clear();
                    s.sort_items.clear();
                    s.year_items.clear();
                }
                _ => {}
            }

            s.browse_items = (0..browse_count)
                .map(|i| (format!("bi-{i}"), String::new()))
                .collect();
            s.browse_empty = browse_count == 0 && !self.loading;
            if s.browse_empty {
                match self.route {
                    Route::Watchlist => {
                        s.empty_title = "Your watchlist is empty".into();
                        s.empty_desc = "Save movies and series from any page to track what to watch next.".into();
                    }
                    Route::Search => {
                        s.empty_title = "No matching titles found".into();
                        s.empty_desc = "Try another title or switch the filter above.".into();
                    }
                    _ => {
                        s.empty_title = "Nothing to display yet".into();
                        s.empty_desc = "Switch category or genre, or check your connection.".into();
                    }
                }
            }
            s.has_pager = !matches!(self.route, Route::Watchlist) && self.browse.total_pages > 1;
            s.page_label = format!("Page {} of {}", self.browse.page, self.browse.total_pages);
        }

        // Details
        if s.show_details {
            if let Some(d) = &self.detail {
                s.detail_crumb = format!(
                    "{}  /  {}",
                    if d.item.kind == MediaKind::Movie {
                        "Movies"
                    } else {
                        "Series"
                    },
                    d.item.title
                );
                s.detail_overview = if d.item.overview.trim().is_empty() {
                    "No synopsis is available for this title.".into()
                } else {
                    d.item.overview.clone()
                };
                s.has_facts = true;
                s.fact_rating = if d.item.vote_average > 0. {
                    format!("★ {:.1} / 10", d.item.vote_average)
                } else {
                    "Unrated".into()
                };
                s.fact_release = if d.item.release_date.is_empty() {
                    "TBA".into()
                } else {
                    d.item.release_date.clone()
                };
                if d.item.kind == MediaKind::Movie {
                    s.fact_len_label = "RUNTIME".into();
                    s.fact_len = match d.runtime_minutes {
                        Some(m) if m >= 60 => format!("{}h {}m", m / 60, m % 60),
                        Some(m) => format!("{m} min"),
                        None => "—".into(),
                    };
                } else {
                    s.fact_len_label = "EPISODES".into();
                    s.fact_len = match (d.number_of_seasons, d.number_of_episodes) {
                        (Some(ss), Some(ep)) => format!(
                            "{ss} season{} · {ep} ep",
                            if ss == 1 { "" } else { "s" }
                        ),
                        (Some(ss), None) => format!("{ss} season{}", if ss == 1 { "" } else { "s" }),
                        _ => "—".into(),
                    };
                }
                s.fact_lang = if d.original_language.is_empty() {
                    "—".into()
                } else {
                    d.original_language.clone()
                };

                s.has_cast = !d.cast.is_empty();
                s.cast_items = d
                    .cast
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (format!("cast-{i}"), String::new()))
                    .collect();

                s.has_seasons = d.item.kind == MediaKind::Tv && !d.seasons.is_empty();
                let active_meta = d
                    .seasons
                    .iter()
                    .find(|ss| ss.season_number == self.selected_season)
                    .map(|ss| {
                        let yr = if ss.year().is_empty() {
                            String::new()
                        } else {
                            format!("  ·  {}", ss.year())
                        };
                        let label = if ss.name.trim().is_empty() {
                            format!("Season {}", ss.season_number)
                        } else {
                            ss.name.clone()
                        };
                        let watched = self
                            .watch_history
                            .watched_count_for_season(d.item.id, ss.season_number);
                        if watched > 0 {
                            format!(
                                "{label}  ·  {watched}/{} watched{yr}",
                                ss.episode_count
                            )
                        } else {
                            format!("{label}  ·  {} episodes{yr}", ss.episode_count)
                        }
                    })
                    .unwrap_or_else(|| {
                        format!(
                            "{} season{}",
                            d.seasons.len(),
                            if d.seasons.len() == 1 { "" } else { "s" }
                        )
                    });
                s.seasons_meta = active_meta;
                s.season_items = d
                    .seasons
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (format!("sea-{i}"), String::new()))
                    .collect();

                let ep_count = if s.has_seasons {
                    self.season_cache
                        .get(&(d.item.id, self.selected_season))
                        .map_or(0, |v| v.len().min(36))
                } else {
                    0
                };
                s.episodes_loading = s.has_seasons && self.episodes_loading && ep_count == 0;
                s.has_episodes = s.has_seasons && ep_count > 0;
                s.episode_items = (0..ep_count)
                    .map(|i| (format!("epi-{i}"), String::new()))
                    .collect();

                s.has_collection = d.collection.is_some();
                s.collection_name = d
                    .collection
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_default();

                s.has_recs = !d.recommendations.is_empty();
                s.rec_items = d
                    .recommendations
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (format!("rec-{i}"), String::new()))
                    .collect();

                s.has_similar = !d.similar.is_empty();
                s.similar_items = d
                    .similar
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (format!("sim-{i}"), String::new()))
                    .collect();
            } else {
                s.detail_crumb = "Details".into();
                s.detail_overview = if self.loading {
                    "Fetching synopsis, cast, and recommendations…".into()
                } else {
                    "Could not load details.".into()
                };
                s.has_facts = false;
                s.has_cast = false;
                s.has_seasons = false;
                s.has_episodes = false;
                s.episodes_loading = false;
                s.has_collection = false;
                s.has_recs = false;
                s.has_similar = false;
                s.cast_items.clear();
                s.season_items.clear();
                s.episode_items.clear();
                s.rec_items.clear();
                s.similar_items.clear();
            }
        }
    }

    fn active_nav_id(&self) -> &'static str {
        match self.route {
            Route::Home => "nav_home",
            Route::Movies => "nav_movies",
            Route::Series => "nav_series",
            Route::Watchlist => "nav_watchlist",
            Route::Settings => "nav_settings",
            Route::Search | Route::Details(_, _) | Route::Person(_) | Route::Player(_) => "",
        }
    }

    fn category_labels(&self) -> Vec<(&'static str, &'static str)> {
        match self.route {
            Route::Movies => vec![
                ("cat-popular", "Popular"),
                ("cat-now_playing", "Now Playing"),
                ("cat-top_rated", "Top Rated"),
                ("cat-upcoming", "Upcoming"),
            ],
            Route::Series => vec![
                ("cat-popular", "Popular"),
                ("cat-airing_today", "Airing Today"),
                ("cat-on_the_air", "On The Air"),
                ("cat-top_rated", "Top Rated"),
            ],
            Route::Search | Route::Watchlist => vec![
                ("cat-all", "All"),
                ("cat-movie", "Movies"),
                ("cat-tv", "Series"),
            ],
            _ => Vec::new(),
        }
    }

    fn active_cat_id(&self) -> String {
        match self.route {
            Route::Movies => format!("cat-{}", self.movie_cat),
            Route::Series => format!("cat-{}", self.series_cat),
            Route::Search => format!("cat-{}", self.search_filter),
            Route::Watchlist => format!("cat-{}", self.watch_filter),
            _ => String::new(),
        }
    }

    fn active_gen_id(&self) -> String {
        match self.route {
            Route::Movies => self
                .movie_genre
                .map(|g| format!("gen-{g}"))
                .unwrap_or_else(|| "gen-all".into()),
            Route::Series => self
                .series_genre
                .map(|g| format!("gen-{g}"))
                .unwrap_or_else(|| "gen-all".into()),
            _ => String::new(),
        }
    }

    fn trigger_search(&mut self) {
        let q = self.state.query.trim().to_string();
        if q.is_empty() {
            self.notice = "Type a movie or TV series title to search.".into();
            self.refresh_state();
            return;
        }
        self.submitted_query = q;
        self.search_filter = "all";
        self.navigate_to(Route::Search, true, None);
    }

    fn step_hero(&mut self, delta: isize) {
        let n = self.hero_items().len();
        if n == 0 {
            return;
        }
        self.hero_index = (self.hero_index as isize + delta).rem_euclid(n as isize) as usize;
        self.queue_visible_images();
        self.refresh_state();
        self.ui.invalidate();
    }

    fn toggle_watch(&mut self, item: &MediaItem) {
        let added = self.watchlist.toggle(item);
        if added {
            self.show_toast(format!("Added \"{}\" to Watchlist", item.title));
        } else {
            self.show_toast(format!("Removed \"{}\" from Watchlist", item.title));
        }
        self.refresh_state();
        self.ui.invalidate();
    }

    // ---- Click handlers called by sprig_click! ----

    fn on_go_home(&mut self, _: Click) {
        self.navigate_to(Route::Home, false, None);
    }
    fn on_go_movies(&mut self, _: Click) {
        self.navigate_to(Route::Movies, false, None);
    }
    fn on_go_series(&mut self, _: Click) {
        self.navigate_to(Route::Series, false, None);
    }
    fn on_go_watchlist(&mut self, _: Click) {
        self.navigate_to(Route::Watchlist, false, None);
    }
    fn on_go_settings(&mut self, _: Click) {
        self.navigate_to(Route::Settings, false, None);
    }
    fn on_pick_provider(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(p) = PROVIDERS.get(i)
        {
            self.settings.provider_id = p.id.to_string();
            self.settings.save();
            self.show_toast(format!("Default server: {}", p.name));
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_test_servers(&mut self, _: Click) {
        if self.ping_pending > 0 {
            return;
        }
        self.server_pings.clear();
        self.ping_pending = PROVIDERS.len();
        self.show_toast("Testing embed servers…");
        for p in PROVIDERS {
            let tx = self.api_tx.clone();
            let wake = self.wake.clone();
            let id = p.id;
            let domain = p.domain;
            std::thread::spawn(move || {
                let res = probe_provider(domain);
                let _ = tx.send(ApiEvent {
                    seq: 0,
                    reply: ApiReply::ServerPing {
                        provider_id: id,
                        res,
                    },
                });
                if let Some(w) = wake {
                    w();
                }
            });
        }
        self.refresh_state();
        self.ui.invalidate();
    }
    fn save_tmdb_drafts(&mut self, close_modal: bool) -> bool {
        let rat = self.rat_draft.trim().to_string();
        let api = self.api_draft.trim().to_string();
        if rat.is_empty() && api.is_empty() {
            self.show_toast("Enter or paste a token or API key first");
            return false;
        }
        self.rat_draft = rat.clone();
        self.api_draft = api.clone();
        self.settings.tmdb_rat_override = rat;
        self.settings.tmdb_api_override = api;
        self.settings.save();
        if close_modal {
            self.setup_modal_open = false;
            self.active_input = ActiveInput::None;
            self.selecting_field = ActiveInput::None;
        }
        self.reload_tmdb_client();
        self.show_toast("TMDB credentials saved locally");
        self.refresh_state();
        self.ui.invalidate();
        true
    }
    fn paste_into_key(&mut self, is_rat: bool, target: ActiveInput) {
        if let Some(text) = win_helpers::read_clipboard_text() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let end = trimmed.chars().count();
                if is_rat {
                    self.rat_draft = trimmed.to_string();
                    self.rat_field.sel.collapse_to(end);
                } else {
                    self.api_draft = trimmed.to_string();
                    self.api_field.sel.collapse_to(end);
                }
                self.active_input = target;
                self.caret_timer = 0.0;
                self.show_toast("Pasted — click Save to apply");
            } else {
                self.show_toast("Clipboard is empty");
            }
        } else {
            self.show_toast("Clipboard is empty");
        }
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_toggle_show_rat(&mut self, _: Click) {
        self.show_rat = !self.show_rat;
        self.ui.invalidate();
    }
    fn on_toggle_show_api(&mut self, _: Click) {
        self.show_api = !self.show_api;
        self.ui.invalidate();
    }
    fn on_save_tmdb_creds(&mut self, _: Click) {
        self.save_tmdb_drafts(false);
    }
    fn on_paste_tmdb_rat(&mut self, _: Click) {
        self.paste_into_key(true, ActiveInput::SettingsRat);
    }
    fn on_paste_tmdb_api(&mut self, _: Click) {
        self.paste_into_key(false, ActiveInput::SettingsApi);
    }
    fn on_clear_tmdb_override(&mut self, _: Click) {
        self.rat_draft.clear();
        self.api_draft.clear();
        self.rat_field.sel.collapse_to(0);
        self.api_field.sel.collapse_to(0);
        self.rat_field.scroll_x.set(0.);
        self.api_field.scroll_x.set(0.);
        self.settings.tmdb_rat_override.clear();
        self.settings.tmdb_api_override.clear();
        self.settings.save();
        self.reload_tmdb_client();
        self.show_toast("Cleared saved TMDB credentials");
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_clear_history(&mut self, _: Click) {
        self.watch_history.clear();
        self.show_toast("Cleared watch history");
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_open_continue(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(entry) = self.watch_history.recent.get(i).cloned()
        {
            let target = PlayerTarget {
                kind: entry.item.kind,
                id: entry.item.id,
                title: entry.item.title.clone(),
                mode: PlayMode::Main,
                provider_id: entry.provider_id.clone(),
                season: entry.season,
                episode: entry.episode,
                max_seasons: 99,
                episode_counts: Vec::new(),
                trailer_key: None,
            };
            self.watch_history.record(
                &entry.item,
                entry.season,
                entry.episode,
                &entry.provider_id,
            );
            self.open_player(target, None);
        }
    }
    fn on_pick_sort(&mut self, e: Click) {
        let Some(idx) = e.row else { return };
        let Some(&(val, _)) = SORT_OPTIONS.get(idx) else { return };
        match self.route {
            Route::Movies => {
                self.movie_sort = val;
                self.request_browse(Route::Movies, 1);
            }
            Route::Series => {
                self.series_sort = val;
                self.request_browse(Route::Series, 1);
            }
            _ => {}
        }
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_pick_year(&mut self, e: Click) {
        let Some(idx) = e.row else { return };
        let Some(&(val, _)) = YEAR_OPTIONS.get(idx) else { return };
        match self.route {
            Route::Movies => {
                self.movie_year = val;
                self.request_browse(Route::Movies, 1);
            }
            Route::Series => {
                self.series_year = val;
                self.request_browse(Route::Series, 1);
            }
            _ => {}
        }
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_open_cast(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(member) = self.detail.as_ref().and_then(|d| d.cast.get(i))
            && member.id > 0
        {
            self.navigate_to(Route::Person(member.id), true, None);
        }
    }
    fn on_open_similar(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self
                .detail
                .as_ref()
                .and_then(|d| d.similar.get(i))
                .cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_open_person_credit(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self
                .person
                .as_ref()
                .and_then(|p| p.credits.get(i))
                .cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_toggle_block_popups(&mut self, _: Click) {
        self.settings.block_popups = !self.settings.block_popups;
        self.settings.save();
        self.player
            .borrow()
            .set_shield(self.settings.block_popups, self.settings.block_ads);
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_toggle_block_ads(&mut self, _: Click) {
        self.settings.block_ads = !self.settings.block_ads;
        self.settings.save();
        self.player
            .borrow()
            .set_shield(self.settings.block_popups, self.settings.block_ads);
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_toggle_autoplay(&mut self, _: Click) {
        self.settings.autoplay = !self.settings.autoplay;
        self.settings.save();
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_pick_sub_lang(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(&(code, _)) = SUB_LANGS.get(i)
        {
            self.settings.sub_lang = code.to_string();
            self.settings.save();
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_clear_cache(&mut self, _: Click) {
        let removed = self.images.clear_disk_cache();
        self.show_toast(format!("Cleared {removed} cached image(s)"));
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_cycle_player_server(&mut self, _: Click) {
        let next_target = if let Route::Player(mut t) = self.route.clone() {
            t.provider_id = next_provider_id(&t.provider_id).to_string();
            t.mode = PlayMode::Main;
            Some(t)
        } else {
            None
        };
        if let Some(t) = next_target {
            let pname = find_provider(&t.provider_id).name;
            let url = t.embed_url(&self.settings);
            self.route = Route::Player(t);
            self.player
                .borrow_mut()
                .show_url_keeping_fullscreen(url, self.wake.clone());
            self.show_toast(format!("Switched to {pname}"));
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_go_back(&mut self, _: Click) {
        let prev = self.history.pop().unwrap_or(Route::Home);
        self.navigate_to(prev, false, None);
    }
    fn on_run_search(&mut self, _: Click) {
        self.trigger_search();
    }
    fn on_open_hero(&mut self, _: Click) {
        if let Some(item) = self.current_hero().cloned() {
            self.open_item(&item, None);
        } else if self.client.is_none() {
            self.navigate_to(Route::Settings, false, None);
        }
    }
    fn on_open_trending(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self.home.as_ref().and_then(|h| h.trending.get(i)).cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_open_home_movie(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self
                .home
                .as_ref()
                .and_then(|h| h.popular_movies.get(i))
                .cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_open_home_series(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self
                .home
                .as_ref()
                .and_then(|h| h.top_series.get(i))
                .cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_open_home_upcoming(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self
                .home
                .as_ref()
                .and_then(|h| h.upcoming_movies.get(i))
                .cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_pick_category(&mut self, e: Click) {
        let Some(idx) = e.row else { return };
        match self.route {
            Route::Movies => {
                let cats = ["popular", "now_playing", "top_rated", "upcoming"];
                if let Some(&cat) = cats.get(idx) {
                    self.movie_cat = cat;
                    self.request_browse(Route::Movies, 1);
                }
            }
            Route::Series => {
                let cats = ["popular", "airing_today", "on_the_air", "top_rated"];
                if let Some(&cat) = cats.get(idx) {
                    self.series_cat = cat;
                    self.request_browse(Route::Series, 1);
                }
            }
            Route::Search => {
                let cats = ["all", "movie", "tv"];
                if let Some(&f) = cats.get(idx) {
                    self.search_filter = f;
                    self.queue_visible_images();
                }
            }
            Route::Watchlist => {
                let cats = ["all", "movie", "tv"];
                if let Some(&f) = cats.get(idx) {
                    self.watch_filter = f;
                    self.queue_visible_images();
                }
            }
            _ => {}
        }
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_pick_genre(&mut self, e: Click) {
        let Some(idx) = e.row else { return };
        match self.route {
            Route::Movies => {
                if let Some(&(gid, _)) = movie_genres().get(idx) {
                    self.movie_genre = gid;
                    self.request_browse(Route::Movies, 1);
                }
            }
            Route::Series => {
                if let Some(&(gid, _)) = series_genres().get(idx) {
                    self.series_genre = gid;
                    self.request_browse(Route::Series, 1);
                }
            }
            _ => {}
        }
        self.refresh_state();
        self.ui.invalidate();
    }
    fn on_open_browse(&mut self, e: Click) {
        if let Some(i) = e.row {
            let items = self.filtered_browse_items();
            if let Some(item) = items.get(i) {
                self.open_item(item, None);
            }
        }
    }
    fn on_prev_page(&mut self, _: Click) {
        if self.browse.page > 1 {
            let r = self.route.clone();
            self.request_browse(r, self.browse.page - 1);
            self.refresh_state();
        }
    }
    fn on_next_page(&mut self, _: Click) {
        if self.browse.page < self.browse.total_pages {
            let r = self.route.clone();
            self.request_browse(r, self.browse.page + 1);
            self.refresh_state();
        }
    }
    fn on_open_rec(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(item) = self
                .detail
                .as_ref()
                .and_then(|d| d.recommendations.get(i))
                .cloned()
        {
            self.open_item(&item, None);
        }
    }
    fn on_pick_season(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(d) = self.detail.clone()
            && let Some(season) = d.seasons.get(i)
        {
            self.selected_season = season.season_number;
            self.request_season_episodes(d.item.id, season.season_number);
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_open_episode(&mut self, e: Click) {
        if let Some(i) = e.row
            && let Some(d) = self.detail.clone()
            && let Some(ep) = self
                .season_cache
                .get(&(d.item.id, self.selected_season))
                .and_then(|list| list.get(i))
        {
            let target = PlayerTarget::from_detail(
                &d,
                PlayMode::Main,
                &self.settings.provider_id,
                self.selected_season,
                ep.episode_number,
            );
            self.watch_history.record(
                &d.item,
                self.selected_season,
                ep.episode_number,
                &self.settings.provider_id,
            );
            self.open_player(target, None);
        }
    }
    fn on_close_player(&mut self, _: Click) {
        self.player.borrow_mut().hide();
        let prev = self.history.pop().unwrap_or(Route::Home);
        self.navigate_to(prev, false, None);
    }
    fn on_prev_episode(&mut self, _: Click) {
        let next_target = if let Route::Player(mut t) = self.route.clone() {
            if t.episode > 1 {
                t.episode -= 1;
            } else if t.season > 1 {
                t.season -= 1;
                t.episode = t.current_max_episode().unwrap_or(1);
            } else {
                return;
            }
            Some(t)
        } else {
            None
        };
        if let Some(t) = next_target {
            if let Some(d) = &self.detail
                && d.item.id == t.id
                && d.item.kind == t.kind
            {
                self.watch_history
                    .record(&d.item, t.season, t.episode, &t.provider_id);
            }
            let url = t.embed_url(&self.settings);
            self.route = Route::Player(t);
            self.player
                .borrow_mut()
                .show_url_keeping_fullscreen(url, self.wake.clone());
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_next_episode(&mut self, _: Click) {
        let next_target = if let Route::Player(mut t) = self.route.clone() {
            let max_ep = t.current_max_episode();
            if max_ep.is_some_and(|m| t.episode >= m) && t.season < t.max_seasons {
                t.season += 1;
                t.episode = 1;
            } else {
                t.episode += 1;
            }
            Some(t)
        } else {
            None
        };
        if let Some(t) = next_target {
            if let Some(d) = &self.detail
                && d.item.id == t.id
                && d.item.kind == t.kind
            {
                self.watch_history
                    .record(&d.item, t.season, t.episode, &t.provider_id);
            }
            let url = t.embed_url(&self.settings);
            self.route = Route::Player(t);
            self.player
                .borrow_mut()
                .show_url_keeping_fullscreen(url, self.wake.clone());
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_toggle_player_mode(&mut self, _: Click) {
        let next_target = if let Route::Player(mut t) = self.route.clone() {
            t.mode = match t.mode {
                PlayMode::Main if t.trailer_key.is_some() => PlayMode::Trailer,
                _ => PlayMode::Main,
            };
            Some(t)
        } else {
            None
        };
        if let Some(t) = next_target {
            let url = t.embed_url(&self.settings);
            self.route = Route::Player(t);
            self.player
                .borrow_mut()
                .show_url_keeping_fullscreen(url, self.wake.clone());
            self.refresh_state();
            self.ui.invalidate();
        }
    }
    fn on_open_player_external(&mut self, _: Click) {
        if let Route::Player(ref t) = self.route {
            open_https_url(&t.external_url(&self.settings));
        }
    }
}

fn open_https_url(url: &str) {
    if !is_allowed_external_url(url) {
        return;
    }
    unsafe {
        use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let op = HSTRING::from("open");
        let target = HSTRING::from(url);
        ShellExecuteW(None, &op, &target, None, None, SW_SHOWNORMAL);
    }
}

impl Application for SprigMovies {
    type Page = Page;

    fn accepts_file_drops(&self) -> bool {
        false
    }

    fn attach(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(hwnd) = window_chrome::apply_custom_titlebar() {
            self.player.borrow_mut().set_hwnd(hwnd);
        }
        self.wake = Some(wake.clone());
        self.images.start_workers(wake);
        if self.home.is_none() && self.client.is_some() {
            self.request_home();
            self.refresh_state();
        }
    }

    fn update(&mut self) {
        let mut changed = self.images.drain();
        while let Ok(ev) = self.api_rx.try_recv() {
            match ev.reply {
                ApiReply::ServerPing { provider_id, res } => {
                    self.server_pings.insert(provider_id, res);
                    self.ping_pending = self.ping_pending.saturating_sub(1);
                    if self.ping_pending == 0 {
                        let ok = self.server_pings.values().filter(|r| r.is_ok()).count();
                        self.show_toast(format!("{ok}/{} servers reachable", PROVIDERS.len()));
                    }
                    changed = true;
                    continue;
                }
                ApiReply::SeasonEpisodes { tv_id, season, res } => {
                    if ev.seq == self.ep_req_seq {
                        self.episodes_loading = false;
                    }
                    if let Ok(eps) = res {
                        self.season_cache.insert((tv_id, season), eps);
                        self.queue_visible_images();
                    }
                    changed = true;
                    continue;
                }
                _ => {}
            }
            if ev.seq != self.req_seq {
                continue;
            }
            self.loading = false;
            match ev.reply {
                ApiReply::Home(Ok(bundle)) => {
                    self.home = Some(bundle);
                    self.hero_index = 0;
                    self.notice.clear();
                    self.queue_visible_images();
                }
                ApiReply::Home(Err(err)) => {
                    self.notice = format!("Could not load home page: {err}");
                }
                ApiReply::Browse { route, res } => {
                    if route == self.route {
                        match res {
                            Ok(page) => {
                                self.browse = page;
                                self.notice.clear();
                                self.queue_visible_images();
                            }
                            Err(err) => {
                                self.notice = format!("TMDB request failed: {err}");
                            }
                        }
                    }
                }
                ApiReply::Detail(Ok(detail)) => {
                    let tv_first_season = (detail.item.kind == MediaKind::Tv)
                        .then(|| detail.seasons.first().map(|s| s.season_number))
                        .flatten();
                    let tv_id = detail.item.id;
                    self.detail = Some(detail);
                    self.notice.clear();
                    if let Some(s1) = tv_first_season {
                        self.selected_season = s1;
                        self.request_season_episodes(tv_id, s1);
                    }
                    self.queue_visible_images();
                }
                ApiReply::Detail(Err(err)) => {
                    self.notice = format!("Could not load details: {err}");
                }
                ApiReply::Person(Ok(person)) => {
                    self.person = Some(person);
                    self.notice.clear();
                    self.queue_visible_images();
                }
                ApiReply::Person(Err(err)) => {
                    self.notice = format!("Could not load actor profile: {err}");
                }
                ApiReply::SeasonEpisodes { .. } | ApiReply::ServerPing { .. } => {}
            }
            changed = true;
        }
        if changed || matches!(self.route, Route::Player(_)) {
            self.refresh_state();
            self.ui.invalidate();
        }
    }

    fn pointer(&mut self, page: &Page, x: f32, y: f32) -> bool {
        let (view_w, page_h, scroll_y) = self.scroll_metrics(page);
        self.last_w = view_w;
        self.page_h = page_h;
        self.scroll_y = scroll_y;

        // Fresh-start setup modal captures all pointer interaction while open.
        if self.setup_modal_open {
            let geom = setup_modal_geom(view_w, self.last_h);
            if matches!(self.selecting_field, ActiveInput::ModalRat | ActiveInput::ModalApi) {
                let (rect, field) = if self.selecting_field == ActiveInput::ModalRat {
                    (geom.rat_input, &mut self.rat_field)
                } else {
                    (geom.api_input, &mut self.api_field)
                };
                let rel_x = x - (rect.x + 12.0) + field.scroll_x.get();
                let next_cur = win_helpers::closest_char_index(&field.char_xs.borrow(), rel_x);
                if next_cur != field.sel.cursor {
                    field.sel.cursor = next_cur;
                    self.caret_timer = 0.0;
                    self.ui.invalidate();
                    return true;
                }
                return false;
            }
            let hover_id = if geom.close.contains((x, y)) {
                Some("modal_close")
            } else if geom.rat_input.contains((x, y)) {
                Some("modal_rat_input")
            } else if geom.rat_show.contains((x, y)) {
                Some("modal_rat_show")
            } else if geom.rat_paste.contains((x, y)) {
                Some("modal_rat_paste")
            } else if geom.api_input.contains((x, y)) {
                Some("modal_api_input")
            } else if geom.api_show.contains((x, y)) {
                Some("modal_api_show")
            } else if geom.api_paste.contains((x, y)) {
                Some("modal_api_paste")
            } else if geom.save.contains((x, y)) {
                Some("modal_save")
            } else if geom.settings.contains((x, y)) {
                Some("modal_settings")
            } else if geom.skip.contains((x, y)) {
                Some("modal_skip")
            } else {
                None
            }
            .map(str::to_string);
            win_helpers::set_hand_cursor(
                hover_id
                    .as_deref()
                    .is_some_and(|s| s != "modal_rat_input" && s != "modal_api_input"),
            );
            let changed = self.hovered_id != hover_id;
            if changed {
                self.hovered_id = hover_id;
                self.ui.invalidate();
            }
            return changed;
        }

        // Handle active drag-selection inside Settings key inputs.
        if matches!(
            self.selecting_field,
            ActiveInput::SettingsRat | ActiveInput::SettingsApi
        ) {
            let id = if self.selecting_field == ActiveInput::SettingsRat {
                "settings_rat_input"
            } else {
                "settings_api_input"
            };
            if let Some(rb) = self.ui.bounds(page, id) {
                let field = if self.selecting_field == ActiveInput::SettingsRat {
                    &mut self.rat_field
                } else {
                    &mut self.api_field
                };
                let rel_x = x - (rb.x + 12.0) + field.scroll_x.get();
                let next_cur = win_helpers::closest_char_index(&field.char_xs.borrow(), rel_x);
                if next_cur != field.sel.cursor {
                    field.sel.cursor = next_cur;
                    self.caret_timer = 0.0;
                    self.ui.invalidate();
                    return true;
                }
                return false;
            }
        }

        // Handle active drag-selection inside the search input.
        if self.selecting_input
            && self.ui.focused() == fields::QUERY.0
            && let Some(sb) = self.ui.bounds(page, "search_input")
        {
            let rel_x = x - (sb.x + 15.0);
            let next_cur = win_helpers::closest_char_index(&self.query_char_xs.borrow(), rel_x);
            if next_cur != self.input_sel.cursor {
                self.input_sel.cursor = next_cur;
                self.caret_timer = 0.0;
                self.ui.invalidate();
                return true;
            }
            return false;
        }

        // Handle active scrollbar thumb dragging smoothly.
        if let Some(grab_offset) = self.scrollbar_drag {
            if let Some(geom) = scrollbar_geom(view_w, self.last_h, page_h, scroll_y)
                && geom.travel > 0.
            {
                let next_t = ((y - grab_offset - geom.track.y) / geom.travel).clamp(0., 1.);
                let target_scroll = next_t * geom.max_scroll;
                let delta = scroll_y - target_scroll;
                if delta.abs() > 0.25 {
                    self.ui.scroll_by(page, self.last_h, delta);
                    self.scroll_y = target_scroll;
                    self.ui.invalidate();
                    return true;
                }
            }
            return false;
        }

        // Reveal scrollbar when hovering near the right edge of the window.
        let near_right = x.is_finite()
            && y.is_finite()
            && page_h > self.last_h + 1.0
            && x >= view_w - 30.
            && x <= view_w + 4.
            && y >= 0.
            && y <= self.last_h;
        let thumb_hot = near_right
            && scrollbar_geom(view_w, self.last_h, page_h, scroll_y).is_some_and(|g| {
                let hit = Box2::new(g.thumb.x - 6., g.thumb.y, g.thumb.w + 10., g.thumb.h);
                hit.contains((x, y))
            });
        let sb_changed = self.scrollbar_hover != near_right || self.scrollbar_thumb_hot != thumb_hot;
        self.scrollbar_hover = near_right;
        self.scrollbar_thumb_hot = thumb_hot;

        let css_changed = self.ui.hover(page, x, y);

        // Precise hover detection for floating glass hero / detail controls
        let mut hover_id: Option<String> = None;
        if self.route == Route::Home
            && let Some(hb) = self.ui.bounds(page, "home_hero_canvas")
            && hb.contains((x, y))
        {
            let btns = hero_buttons(hb);
            hover_id = Some(
                if btns.details.contains((x, y)) {
                    "hero_details"
                } else if btns.watchlist.contains((x, y)) {
                    "hero_watch"
                } else if btns.prev.contains((x, y)) {
                    "hero_prev"
                } else if btns.next.contains((x, y)) {
                    "hero_next"
                } else {
                    "home_hero_canvas"
                }
                .into(),
            );
        } else if matches!(self.route, Route::Details(_, _))
            && let Some(d) = &self.detail
            && let Some(db) = self.ui.bounds(page, "detail_hero_canvas")
            && db.contains((x, y))
        {
            let btns = detail_buttons(db, d.trailer_key.is_some());
            if btns.play.contains((x, y)) {
                hover_id = Some("detail_play".into());
            } else if btns.trailer.is_some_and(|r| r.contains((x, y))) {
                hover_id = Some("detail_trailer".into());
            } else if btns.watchlist.contains((x, y)) {
                hover_id = Some("detail_watch".into());
            } else if btns.tmdb.contains((x, y)) {
                hover_id = Some("detail_tmdb".into());
            }
        }

        if hover_id.is_none() {
            hover_id = self.ui.hit(page, x, y).and_then(|s| {
                let interactive = s.starts_with("ht-")
                    || s.starts_with("hm-")
                    || s.starts_with("hs-")
                    || s.starts_with("hu-")
                    || s.starts_with("bi-")
                    || s.starts_with("cw-")
                    || s.starts_with("rec-")
                    || s.starts_with("sim-")
                    || s.starts_with("pc-")
                    || s.starts_with("cast-")
                    || s.starts_with("sea-")
                    || s.starts_with("epi-")
                    || s.starts_with("prov-")
                    || s.starts_with("lang-")
                    || s.starts_with("srt-")
                    || s.starts_with("yr-")
                    || s.starts_with("cat-")
                    || s.starts_with("gen-")
                    || s.starts_with("nav_")
                    || matches!(
                        s,
                        "brand_btn"
                            | "search_go"
                            | "see_all_movies"
                            | "see_all_series"
                            | "page_prev"
                            | "page_next"
                            | "back_btn"
                            | "person_back_btn"
                            | "empty_action"
                            | "clear_history_btn"
                            | "player_back"
                            | "player_server_btn"
                            | "ep_prev"
                            | "ep_next"
                            | "player_mode_btn"
                            | "player_ext_btn"
                            | "popups_toggle"
                            | "ads_toggle"
                            | "autoplay_toggle"
                            | "test_servers_btn"
                            | "notice_settings_btn"
                            | "rat_show_btn"
                            | "api_show_btn"
                            | "save_creds_btn"
                            | "paste_rat_btn"
                            | "paste_api_btn"
                            | "clear_creds_btn"
                            | "clear_cache_btn"
                    );
                interactive.then(|| s.to_string())
            });
        }

        win_helpers::set_hand_cursor(
            hover_id.is_some() || self.scrollbar_thumb_hot || self.scrollbar_drag.is_some(),
        );
        let card_changed = self.hovered_id != hover_id;
        if card_changed || sb_changed {
            self.hovered_id = hover_id;
            self.ui.invalidate();
        }
        css_changed || card_changed || sb_changed
    }

    fn release(&mut self) {
        self.selecting_input = false;
        self.selecting_field = ActiveInput::None;
        if self.scrollbar_drag.take().is_some() {
            self.ui.invalidate();
        }
    }

    fn animating(&self) -> bool {
        self.ui.motion_running(true)
            || self.ui.focused() == fields::QUERY.0
            || self.active_input != ActiveInput::None
            || self.toast.is_some()
            || self.search_debounce.is_some()
    }

    fn advance(&mut self, elapsed: Duration) {
        let dt = elapsed.as_secs_f32();
        self.ui.advance_motion(elapsed, true);
        if self.ui.focused() == fields::QUERY.0 || self.active_input != ActiveInput::None {
            let was_on = self.caret_timer < 0.52;
            self.caret_timer = (self.caret_timer + dt) % 1.0;
            if was_on != (self.caret_timer < 0.52) {
                self.ui.invalidate();
            }
        }
        if let Some((_, ref mut rem)) = self.toast {
            *rem -= dt;
            if *rem <= 0.0 {
                self.toast = None;
                self.ui.invalidate();
            }
        }
        if let Some(ref mut rem) = self.search_debounce {
            *rem -= dt;
            if *rem <= 0.0 {
                self.search_debounce = None;
                let q = self.state.query.trim().to_string();
                if q.len() >= 2 && q != self.submitted_query {
                    self.trigger_search();
                }
            }
        }
    }

    fn focus_at(&mut self, page: &Page, x: f32, y: f32) {
        if self.setup_modal_open {
            return;
        }
        let prev = self.ui.focused();
        self.ui.focus_at(page, x, y);
        if self.ui.focused() == fields::QUERY.0 {
            self.active_input = ActiveInput::Search;
            // Reclaim Win32 keyboard focus from WebView2 so WM_CHAR reaches search_input!
            self.player.borrow().focus_host_window();
            if prev != fields::QUERY.0 {
                self.caret_timer = 0.0;
                self.ui.invalidate();
            }
        } else {
            if self.active_input == ActiveInput::Search {
                self.active_input = ActiveInput::None;
            }
            if prev == fields::QUERY.0 {
                self.ui.invalidate();
            }
        }
    }

    fn character(&mut self, c: char) -> bool {
        // Esc dismisses the setup modal first; otherwise navigates back.
        if c == '\u{1b}' {
            if self.setup_modal_open {
                self.setup_modal_open = false;
                self.active_input = ActiveInput::None;
                self.selecting_field = ActiveInput::None;
                self.ui.invalidate();
                return true;
            }
            let prev = self.history.pop().unwrap_or(Route::Home);
            self.navigate_to(prev, false, None);
            return true;
        }

        // Tab switches between Read Access Token and API Key inputs cleanly.
        if c == '\t' {
            let next = match self.active_input {
                ActiveInput::ModalRat => Some(ActiveInput::ModalApi),
                ActiveInput::ModalApi => Some(ActiveInput::ModalRat),
                ActiveInput::SettingsRat => Some(ActiveInput::SettingsApi),
                ActiveInput::SettingsApi => Some(ActiveInput::SettingsRat),
                _ if self.setup_modal_open => Some(ActiveInput::ModalRat),
                _ => None,
            };
            if let Some(target) = next {
                self.active_input = target;
                self.caret_timer = 0.0;
                self.ui.invalidate();
                return true;
            }
        }

        // Shared editing & selection handler for Settings and Setup Modal key inputs.
        if matches!(
            self.active_input,
            ActiveInput::SettingsRat
                | ActiveInput::SettingsApi
                | ActiveInput::ModalRat
                | ActiveInput::ModalApi
        ) {
            let is_rat = matches!(
                self.active_input,
                ActiveInput::SettingsRat | ActiveInput::ModalRat
            );
            let in_modal = self.setup_modal_open
                && matches!(
                    self.active_input,
                    ActiveInput::ModalRat | ActiveInput::ModalApi
                );
            self.caret_timer = 0.0;
            let (draft, field) = if is_rat {
                (&mut self.rat_draft, &mut self.rat_field)
            } else {
                (&mut self.api_draft, &mut self.api_field)
            };
            field.sel.clamp(draft);
            match c {
                '\r' | '\n' => {
                    self.save_tmdb_drafts(in_modal);
                    return true;
                }
                '\u{01}' => {
                    field.sel.select_all(draft);
                    self.ui.invalidate();
                    return true;
                }
                '\u{03}' => {
                    let text = if field.sel.has_selection() {
                        field.sel.selected_slice(draft)
                    } else {
                        draft.as_str()
                    };
                    if !text.is_empty() {
                        win_helpers::write_clipboard_text(text);
                    }
                    return true;
                }
                '\u{18}' => {
                    if field.sel.has_selection() {
                        let text = field.sel.selected_slice(draft).to_string();
                        win_helpers::write_clipboard_text(&text);
                        field.sel.delete_selected(draft);
                        self.ui.invalidate();
                        return true;
                    } else if !draft.is_empty() {
                        win_helpers::write_clipboard_text(draft);
                        draft.clear();
                        field.sel.collapse_to(0);
                        field.scroll_x.set(0.);
                        self.ui.invalidate();
                        return true;
                    }
                    return false;
                }
                '\u{16}' => {
                    if let Some(text) = win_helpers::read_clipboard_text() {
                        field.sel.insert(draft, text.trim());
                        self.ui.invalidate();
                        return true;
                    }
                    return false;
                }
                '\u{08}' => {
                    let changed = field.sel.backspace(draft);
                    if changed {
                        self.ui.invalidate();
                    }
                    return changed;
                }
                '\u{7f}' => {
                    let changed = field.sel.backspace_word(draft);
                    if changed {
                        self.ui.invalidate();
                    }
                    return changed;
                }
                '\u{15}' => {
                    draft.clear();
                    field.sel.collapse_to(0);
                    field.scroll_x.set(0.);
                    self.ui.invalidate();
                    return true;
                }
                other => {
                    if !other.is_control() {
                        let mut buf = [0u8; 4];
                        let s = other.encode_utf8(&mut buf);
                        field.sel.insert(draft, s);
                        self.ui.invalidate();
                        return true;
                    }
                    return false;
                }
            }
        }

        if self.setup_modal_open {
            return false;
        }

        if c == '\u{0b}' {
            // Ctrl+K focuses search bar even from WebView2 player!
            self.player.borrow().focus_host_window();
            self.active_input = ActiveInput::Search;
            self.input_sel.select_all(&self.state.query);
            self.caret_timer = 0.0;
            self.ui.invalidate();
            return true;
        }

        if self.ui.focused() != fields::QUERY.0 {
            // Hero carousel shortcuts on Home when not typing.
            if self.route == Route::Home && c == '[' {
                self.step_hero(-1);
                return true;
            }
            if self.route == Route::Home && c == ']' {
                self.step_hero(1);
                return true;
            }
            return false;
        }

        self.input_sel.clamp(&self.state.query);
        self.caret_timer = 0.0;
        match c {
            '\r' | '\n' => {
                self.search_debounce = None;
                self.trigger_search();
                true
            }
            '\u{01}' => {
                // Ctrl+A selects all characters in the search input.
                self.input_sel.select_all(&self.state.query);
                self.ui.invalidate();
                true
            }
            '\u{03}' => {
                // Ctrl+C copies selection (or entire query if collapsed).
                let text = if self.input_sel.has_selection() {
                    self.input_sel.selected_slice(&self.state.query)
                } else {
                    self.state.query.as_str()
                };
                if !text.is_empty() {
                    win_helpers::write_clipboard_text(text);
                }
                true
            }
            '\u{18}' => {
                // Ctrl+X cuts selection (or entire query if collapsed).
                if self.input_sel.has_selection() {
                    let text = self.input_sel.selected_slice(&self.state.query).to_string();
                    win_helpers::write_clipboard_text(&text);
                    self.input_sel.delete_selected(&mut self.state.query);
                    self.search_debounce = (self.state.query.trim().len() >= 2).then_some(0.35);
                    self.ui.invalidate();
                    true
                } else if !self.state.query.is_empty() {
                    win_helpers::write_clipboard_text(&self.state.query);
                    self.state.query.clear();
                    self.input_sel.collapse_to(0);
                    self.search_debounce = None;
                    self.ui.invalidate();
                    true
                } else {
                    false
                }
            }
            '\u{16}' => {
                // Ctrl+V pastes from Windows clipboard, replacing any selection.
                if let Some(text) = win_helpers::read_clipboard_text() {
                    self.input_sel.insert(&mut self.state.query, &text);
                    self.search_debounce = Some(0.32);
                    self.ui.invalidate();
                    true
                } else {
                    false
                }
            }
            '\u{08}' => {
                // Backspace deletes selection or char before cursor.
                let changed = self.input_sel.backspace(&mut self.state.query);
                if changed {
                    self.search_debounce = (self.state.query.trim().len() >= 2).then_some(0.35);
                    self.ui.invalidate();
                }
                changed
            }
            '\u{7f}' => {
                // Ctrl+Backspace deletes selection or previous word.
                let changed = self.input_sel.backspace_word(&mut self.state.query);
                if changed {
                    self.search_debounce = (self.state.query.trim().len() >= 2).then_some(0.35);
                    self.ui.invalidate();
                }
                changed
            }
            '\u{15}' => {
                // Ctrl+U clears the search input.
                self.state.query.clear();
                self.input_sel.collapse_to(0);
                self.search_debounce = None;
                self.ui.invalidate();
                true
            }
            other => {
                if !other.is_control() {
                    let mut buf = [0u8; 4];
                    let s = other.encode_utf8(&mut buf);
                    self.input_sel.insert(&mut self.state.query, s);
                    self.search_debounce = (self.state.query.trim().len() >= 2).then_some(0.35);
                    self.ui.invalidate();
                    true
                } else {
                    false
                }
            }
        }
    }

    fn sync(&mut self) -> bool {
        self.state.sync(&mut self.ui)
    }

    fn relayout_on_click(&self) -> bool {
        self.ui.needs_layout()
    }

    fn relayout_on_update(&self) -> bool {
        self.ui.needs_layout()
    }

    fn click(&mut self, page: &Page, x: f32, y: f32) {
        let (view_w, page_h, scroll_y) = self.scroll_metrics(page);
        self.last_w = view_w;
        self.page_h = page_h;
        self.scroll_y = scroll_y;

        // Fresh-start setup modal swallows all clicks while open.
        if self.setup_modal_open {
            let geom = setup_modal_geom(view_w, self.last_h);
            if geom.close.contains((x, y)) || geom.skip.contains((x, y)) {
                self.setup_modal_open = false;
                self.active_input = ActiveInput::None;
                self.selecting_field = ActiveInput::None;
                self.hovered_id = None;
                self.ui.invalidate();
                return;
            }
            if geom.save.contains((x, y)) {
                self.save_tmdb_drafts(true);
                return;
            }
            if geom.settings.contains((x, y)) {
                self.setup_modal_open = false;
                self.active_input = ActiveInput::None;
                self.selecting_field = ActiveInput::None;
                self.hovered_id = None;
                self.navigate_to(Route::Settings, false, None);
                return;
            }
            if geom.rat_show.contains((x, y)) {
                self.show_rat = !self.show_rat;
                self.ui.invalidate();
                return;
            }
            if geom.api_show.contains((x, y)) {
                self.show_api = !self.show_api;
                self.ui.invalidate();
                return;
            }
            if geom.rat_paste.contains((x, y)) {
                self.paste_into_key(true, ActiveInput::ModalRat);
                return;
            }
            if geom.api_paste.contains((x, y)) {
                self.paste_into_key(false, ActiveInput::ModalApi);
                return;
            }
            for (rect, target, is_rat) in [
                (geom.rat_input, ActiveInput::ModalRat, true),
                (geom.api_input, ActiveInput::ModalApi, false),
            ] {
                if rect.contains((x, y)) {
                    let (draft, field) = if is_rat {
                        (&mut self.rat_draft, &mut self.rat_field)
                    } else {
                        (&mut self.api_draft, &mut self.api_field)
                    };
                    if !draft.is_empty() && x >= rect.x + rect.w - 28. {
                        draft.clear();
                        field.sel.collapse_to(0);
                        field.scroll_x.set(0.);
                        field.last_click = None;
                        self.selecting_field = ActiveInput::None;
                    } else {
                        let rel_x = x - (rect.x + 12.0) + field.scroll_x.get();
                        let pos = win_helpers::closest_char_index(&field.char_xs.borrow(), rel_x);
                        let is_double = field.last_click.is_some_and(|(t, lx)| {
                            t.elapsed() < Duration::from_millis(420) && (x - lx).abs() < 6.0
                        });
                        if is_double && !draft.is_empty() {
                            field.sel.select_all(draft);
                            field.last_click = None;
                            self.selecting_field = ActiveInput::None;
                        } else {
                            field.sel.collapse_to(pos);
                            field.last_click = Some((Instant::now(), x));
                            self.selecting_field = target;
                        }
                    }
                    self.active_input = target;
                    self.caret_timer = 0.0;
                    self.ui.invalidate();
                    return;
                }
            }
            self.active_input = ActiveInput::None;
            self.selecting_field = ActiveInput::None;
            self.ui.invalidate();
            return;
        }

        // Intercept clicks inside Settings TMDB key inputs.
        if self.route == Route::Settings {
            for (id, target, is_rat) in [
                ("settings_rat_input", ActiveInput::SettingsRat, true),
                ("settings_api_input", ActiveInput::SettingsApi, false),
            ] {
                if let Some(rb) = self.ui.bounds(page, id)
                    && rb.contains((x, y))
                {
                    let (draft, field) = if is_rat {
                        (&mut self.rat_draft, &mut self.rat_field)
                    } else {
                        (&mut self.api_draft, &mut self.api_field)
                    };
                    if !draft.is_empty() && x >= rb.x + rb.w - 28. {
                        draft.clear();
                        field.sel.collapse_to(0);
                        field.scroll_x.set(0.);
                        field.last_click = None;
                        self.selecting_field = ActiveInput::None;
                    } else {
                        let rel_x = x - (rb.x + 12.0) + field.scroll_x.get();
                        let pos = win_helpers::closest_char_index(&field.char_xs.borrow(), rel_x);
                        let is_double = field.last_click.is_some_and(|(t, lx)| {
                            t.elapsed() < Duration::from_millis(420) && (x - lx).abs() < 6.0
                        });
                        if is_double && !draft.is_empty() {
                            field.sel.select_all(draft);
                            field.last_click = None;
                            self.selecting_field = ActiveInput::None;
                        } else {
                            field.sel.collapse_to(pos);
                            field.last_click = Some((Instant::now(), x));
                            self.selecting_field = target;
                        }
                    }
                    self.active_input = target;
                    self.caret_timer = 0.0;
                    self.ui.invalidate();
                    return;
                }
            }
        }

        // Intercept clicks inside the search input (clear button, double-click select all, caret/drag start).
        if let Some(sb) = self.ui.bounds(page, "search_input")
            && sb.contains((x, y))
        {
            self.active_input = ActiveInput::Search;
            self.selecting_field = ActiveInput::None;
            if !self.state.query.is_empty() && x >= sb.x + sb.w - 28. {
                self.state.query.clear();
                self.input_sel.collapse_to(0);
                self.selecting_input = false;
                self.last_input_click = None;
                self.search_debounce = None;
                self.caret_timer = 0.0;
                self.ui.invalidate();
                return;
            }
            let rel_x = x - (sb.x + 15.0);
            let pos = win_helpers::closest_char_index(&self.query_char_xs.borrow(), rel_x);
            let is_double = self
                .last_input_click
                .is_some_and(|(t, lx)| t.elapsed() < Duration::from_millis(420) && (x - lx).abs() < 6.0);
            if is_double && !self.state.query.is_empty() {
                self.input_sel.select_all(&self.state.query);
                self.selecting_input = false;
                self.last_input_click = None;
            } else {
                self.input_sel.collapse_to(pos);
                self.selecting_input = true;
                self.last_input_click = Some((Instant::now(), x));
            }
            self.caret_timer = 0.0;
            self.ui.invalidate();
            return;
        }
        self.selecting_input = false;
        self.selecting_field = ActiveInput::None;
        if self.active_input != ActiveInput::Search {
            self.active_input = ActiveInput::None;
        }

        // Intercept clicks on the right-edge scrollbar track or thumb.
        if let Some(geom) = scrollbar_geom(view_w, self.last_h, page_h, scroll_y)
            && x >= geom.track.x - 6.
            && x <= view_w + 4.
            && y >= 0.
            && y <= self.last_h
        {
            self.scrollbar_hover = true;
            if y >= geom.thumb.y && y <= geom.thumb.y + geom.thumb.h {
                self.scrollbar_drag = Some(y - geom.thumb.y);
            } else if geom.travel > 0. {
                let desired_y = (y - geom.thumb.h * 0.5).clamp(geom.track.y, geom.track.y + geom.travel);
                let target_scroll = ((desired_y - geom.track.y) / geom.travel) * geom.max_scroll;
                self.ui.scroll_by(page, self.last_h, scroll_y - target_scroll);
                self.scroll_y = target_scroll;
                self.scrollbar_drag = Some(geom.thumb.h * 0.5);
            }
            self.ui.invalidate();
            return;
        }

        // Intercept floating glass buttons inside hero / details first.
        if self.route == Route::Home
            && self.current_hero().is_some()
            && let Some(hb) = self.ui.bounds(page, "home_hero_canvas")
            && hb.contains((x, y))
        {
            let btns = hero_buttons(hb);
            if btns.prev.contains((x, y)) {
                self.step_hero(-1);
                return;
            }
            if btns.next.contains((x, y)) {
                self.step_hero(1);
                return;
            }
            if btns.watchlist.contains((x, y)) {
                if let Some(hero) = self.current_hero().cloned() {
                    self.toggle_watch(&hero);
                }
                return;
            }
            if btns.details.contains((x, y)) {
                if let Some(hero) = self.current_hero().cloned() {
                    self.open_item(&hero, Some(page));
                }
                return;
            }
        }

        if matches!(self.route, Route::Details(_, _))
            && let Some(d) = self.detail.clone()
            && let Some(db) = self.ui.bounds(page, "detail_hero_canvas")
            && db.contains((x, y))
        {
            let btns = detail_buttons(db, d.trailer_key.is_some());
            if btns.play.contains((x, y)) {
                let target = PlayerTarget::from_detail(
                    &d,
                    PlayMode::Main,
                    &self.settings.provider_id,
                    self.selected_season,
                    1,
                );
                self.watch_history.record(
                    &d.item,
                    self.selected_season,
                    1,
                    &self.settings.provider_id,
                );
                self.open_player(target, Some(page));
                return;
            }
            if btns.trailer.is_some_and(|r| r.contains((x, y))) {
                let target = PlayerTarget::from_detail(
                    &d,
                    PlayMode::Trailer,
                    &self.settings.provider_id,
                    self.selected_season,
                    1,
                );
                self.open_player(target, Some(page));
                return;
            }
            if btns.watchlist.contains((x, y)) {
                self.toggle_watch(&d.item);
                return;
            }
            if btns.tmdb.contains((x, y)) {
                open_https_url(&format!(
                    "https://www.themoviedb.org/{}/{}",
                    d.item.kind.as_str(),
                    d.item.id
                ));
                return;
            }
        }

        let prev_route = self.route.clone();
        sprig_click!(self, page, x, y);
        if self.route != prev_route {
            self.ui.scroll_by(page, self.last_h, 1_000_000.);
            self.scroll_y = 0.;
        }
    }

    fn layout(&self, g: &Graphics, w: u32, h: f32) -> WinResult<Page> {
        self.ui.layout(g, w, h)
    }

    fn scroll_by(&mut self, page: &Page, h: f32, delta: f32) {
        self.last_h = h;
        self.ui.scroll_by(page, h, delta);
        let (view_w, page_h, scroll_y) = self.scroll_metrics(page);
        self.last_w = view_w;
        self.page_h = page_h;
        self.scroll_y = scroll_y;
        self.ui.invalidate();
    }

    fn paint(&self, g: &Graphics, page: &Page, h: f32) -> WinResult<()> {
        self.ui.draw(g, page, h);
        let vis = |b: Box2| b.y < h + 16. && b.y + b.h > -16.;
        let hov = self.hovered_id.as_deref();

        // Etched top rim highlights on smoked-glass structural containers
        for id in ["topbar_glass", "notice_bar", "empty_panel", "overview_panel", "fact_0", "fact_1", "fact_2", "fact_3"] {
            if let Some(b) = self.ui.bounds(page, id)
                && vis(b)
            {
                draw_etched_rim(g, b, 12.);
            }
        }
        if let Some(nb) = self.ui.bounds(page, "notice_settings_btn")
            && vis(nb)
        {
            draw_button(
                g,
                nb,
                "Open Settings  →",
                8.,
                if hov == Some("notice_settings_btn") {
                    ACCENT_HOVER
                } else {
                    ACCENT
                },
                None,
                ACCENT_INK,
                12.5,
            );
        }

        // Top navigation bar controls
        if let Some(bb) = self.ui.bounds(page, "brand_btn")
            && vis(bb)
        {
            draw_brand_mark(g, bb, hov == Some("brand_btn"));
        }
        if let Some(nt) = self.ui.bounds(page, "nav_track")
            && vis(nt)
        {
            g.panel(nt, 10., Some(BG_DARK), Some(0x1f293b), 1.0);
        }
        let active_nav = self.active_nav_id();
        let watch_lbl = if self.watchlist.items.is_empty() {
            "Watchlist".to_string()
        } else {
            format!("Watchlist ({})", self.watchlist.items.len())
        };
        for (id, label) in [
            ("nav_home", "Home"),
            ("nav_movies", "Movies"),
            ("nav_series", "Series"),
            ("nav_watchlist", watch_lbl.as_str()),
            ("nav_settings", "Settings"),
        ] {
            if let Some(nb) = self.ui.bounds(page, id)
                && vis(nb)
            {
                let active = active_nav == id;
                let hovered = hov == Some(id);
                if active {
                    draw_button(g, nb, label, 8., BG_ACTIVE, Some(ACCENT), ACCENT, 12.5);
                } else if hovered {
                    draw_button(g, nb, label, 8., BG_SURFACE_HOVER, Some(BORDER), INK, 12.5);
                } else {
                    g.text(nb, label, 12.5, true, INK_SOFT, 0.5);
                }
            }
        }
        if let Some(sg) = self.ui.bounds(page, "search_go")
            && vis(sg)
        {
            draw_button(
                g,
                sg,
                "Search",
                8.,
                if hov == Some("search_go") {
                    ACCENT_HOVER
                } else {
                    ACCENT
                },
                None,
                ACCENT_INK,
                12.5,
            );
        }

        // Search input selection highlight, repainted text, clear (×) button & blinking caret
        if let Some(sb) = self.ui.bounds(page, "search_input")
            && vis(sb)
        {
            let text_x = sb.x + 15.0;
            let max_text_x = sb.x + sb.w - 30.0;
            let chars: Vec<char> = self.state.query.chars().collect();
            let mut xs = Vec::with_capacity(chars.len() + 1);
            xs.push(0.);
            let mut prefix = String::with_capacity(self.state.query.len());
            for &ch in &chars {
                prefix.push(ch);
                let (w, _) = g.measure(&prefix, 13.0, false);
                xs.push(w);
            }
            let mut sel = self.input_sel;
            sel.clamp(&self.state.query);
            let focused = self.ui.focused() == fields::QUERY.0;
            if focused && sel.has_selection() && !self.state.query.is_empty() {
                let (a, b) = sel.range();
                let sx0 = (text_x + xs[a]).min(max_text_x);
                let sx1 = (text_x + xs[b]).min(max_text_x);
                // Repaint clean interior so ui.draw()'s text sits underneath the highlight cleanly.
                let interior = Box2::new(sb.x + 2.0, sb.y + 2.0, sb.w - 4.0, sb.h - 4.0);
                g.rect(interior, 15.0, 0x0d1320, None);
                if sx1 > sx0 + 0.5 {
                    let sy = sb.y + (sb.h - 19.0) * 0.5;
                    let hi = Box2::new(sx0, sy, sx1 - sx0, 19.0);
                    g.panel(hi, 3.0, Some(0x164e36), Some(0x22c55e), 0.8);
                }
                let text_box = Box2::new(text_x, sb.y, (max_text_x - text_x).max(0.0), sb.h);
                g.text(text_box, &self.state.query, 13.0, false, 0xf8fafc, 0.0);
            }
            if !self.state.query.is_empty() {
                let cx = Box2::new(sb.x + sb.w - 26., sb.y + (sb.h - 22.) * 0.5, 22., 22.);
                g.text(cx, "×", 14.0, true, 0x94a3b8, 0.5);
            }
            if focused && !sel.has_selection() && self.caret_timer < 0.52 {
                let cx = (text_x + xs[sel.cursor]).min(max_text_x);
                let cy = sb.y + (sb.h - 16.0) * 0.5;
                g.rect(Box2::new(cx, cy, 1.8, 16.0), 0.9, ACCENT, None);
            }
            *self.query_char_xs.borrow_mut() = xs;
        }

        // Home overlays
        if self.route == Route::Home {
            if let Some(b) = self.ui.bounds(page, "home_hero_canvas")
                && vis(b)
            {
                if self.client.is_none() && self.home.is_none() {
                    g.panel(b, 22., Some(0x0d1320), Some(0x26354f), 1.2);
                    draw_etched_rim(g, b, 22.);
                    let cy = b.y + b.h * 0.5;
                    let badge = Box2::new(b.x + (b.w - 46.) * 0.5, cy - 86., 46., 46.);
                    g.panel(badge, 14., Some(BG_ACTIVE), Some(ACCENT), 1.2);
                    g.text(badge, "▶", 18.0, true, ACCENT, 0.5);
                    g.text(
                        Box2::new(b.x + 24., cy - 28., b.w - 48., 34.),
                        "Connect TMDB to Start Browsing",
                        24.0,
                        true,
                        INK,
                        0.5,
                    );
                    g.text(
                        Box2::new(b.x + 24., cy + 12., b.w - 48., 22.),
                        "No keys are bundled with this app. Add your Read Access Token or API Key in Settings.",
                        13.0,
                        false,
                        INK_SOFT,
                        0.5,
                    );
                    let cta = Box2::new(b.x + (b.w - 178.) * 0.5, cy + 48., 178., 40.);
                    draw_button(
                        g,
                        cta,
                        "Open Settings  →",
                        10.,
                        if hov == Some("home_hero_canvas") {
                            ACCENT_HOVER
                        } else {
                            ACCENT
                        },
                        None,
                        ACCENT_INK,
                        13.0,
                    );
                } else {
                    let hero = self.current_hero();
                    let key = hero.map(|m| format!("hb:{}", m.key()));
                    let saved = hero.is_some_and(|m| self.watchlist.contains(m.kind, m.id));
                    draw_home_hero(
                        g,
                        b,
                        hero,
                        key.as_deref(),
                        &self.images,
                        hov,
                        saved,
                        self.hero_index,
                        self.hero_items().len(),
                    );
                }
            }

            for id in ["see_all_movies", "see_all_series"] {
                if let Some(b) = self.ui.bounds(page, id)
                    && vis(b)
                {
                    draw_button(
                        g,
                        b,
                        "See all  →",
                        8.,
                        if hov == Some(id) {
                            BG_SURFACE_HOVER
                        } else {
                            BG_SURFACE
                        },
                        Some(BORDER),
                        ACCENT,
                        12.0,
                    );
                }
            }

            if let Some(b) = self.ui.bounds(page, "clear_history_btn")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "Clear",
                    8.,
                    if hov == Some("clear_history_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK_SOFT,
                    12.0,
                );
            }

            for (i, entry) in self.watch_history.recent.iter().take(5).enumerate() {
                let id = format!("cw-{i}");
                if let Some(b) = self.ui.bounds(page, &id)
                    && vis(b)
                {
                    let img_key = format!("p:{}", entry.item.key());
                    let badge = entry.badge_text();
                    let saved = self.watchlist.contains(entry.item.kind, entry.item.id);
                    draw_poster_card_with_badge(
                        g,
                        b,
                        &entry.item,
                        &img_key,
                        &self.images,
                        hov == Some(id.as_str()),
                        saved,
                        Some(&badge),
                    );
                }
            }

            if let Some(home) = &self.home {
                let shelves: &[(&[MediaItem], &str)] = &[
                    (&home.trending, "ht"),
                    (&home.popular_movies, "hm"),
                    (&home.top_series, "hs"),
                    (&home.upcoming_movies, "hu"),
                ];
                for (items, prefix) in shelves {
                    for (i, item) in items.iter().take(5).enumerate() {
                        let id = format!("{prefix}-{i}");
                        if let Some(b) = self.ui.bounds(page, &id)
                            && vis(b)
                        {
                            let img_key = format!("p:{}", item.key());
                            let hovered = hov == Some(id.as_str());
                            let saved = self.watchlist.contains(item.kind, item.id);
                            draw_poster_card(g, b, item, &img_key, &self.images, hovered, saved);
                        }
                    }
                }
            }
        }

        // Browse / Search / Watchlist overlays
        if matches!(
            self.route,
            Route::Movies | Route::Series | Route::Search | Route::Watchlist
        ) {
            let active_cat = self.active_cat_id();
            for (cid, label) in self.category_labels() {
                if let Some(b) = self.ui.bounds(page, cid)
                    && vis(b)
                {
                    let active = cid == active_cat;
                    let fill = if active {
                        BG_ACTIVE
                    } else if hov == Some(cid) {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    };
                    let border = if active { ACCENT } else { BORDER };
                    let ink = if active { ACCENT } else { INK_SOFT };
                    draw_button(g, b, label, 17., fill, Some(border), ink, 12.5);
                }
            }

            let active_gen = self.active_gen_id();
            let g_list = match self.route {
                Route::Movies => movie_genres(),
                Route::Series => series_genres(),
                _ => &[],
            };
            for &(gid, gname) in g_list {
                let key = gid
                    .map(|n| format!("gen-{n}"))
                    .unwrap_or_else(|| "gen-all".into());
                if let Some(b) = self.ui.bounds(page, &key)
                    && vis(b)
                {
                    let active = key == active_gen;
                    let fill = if active {
                        BG_ACTIVE
                    } else if hov == Some(key.as_str()) {
                        BG_SURFACE_HOVER
                    } else {
                        BG_DARK
                    };
                    let border = if active { ACCENT } else { BORDER };
                    let ink = if active { ACCENT } else { INK_SOFT };
                    draw_button(g, b, gname, 15., fill, Some(border), ink, 11.5);
                }
            }

            if matches!(self.route, Route::Movies | Route::Series) {
                let active_sort = if self.route == Route::Movies {
                    self.movie_sort
                } else {
                    self.series_sort
                };
                for &(sk, label) in SORT_OPTIONS {
                    let key = format!("srt-{sk}");
                    if let Some(b) = self.ui.bounds(page, &key)
                        && vis(b)
                    {
                        let active = sk == active_sort;
                        let fill = if active {
                            0x14263a
                        } else if hov == Some(key.as_str()) {
                            BG_SURFACE_HOVER
                        } else {
                            BG_DARK
                        };
                        let border = if active { 0x38bdf8 } else { BORDER };
                        let ink = if active { 0x38bdf8 } else { INK_SOFT };
                        draw_button(g, b, label, 14., fill, Some(border), ink, 11.0);
                    }
                }
                let active_year = if self.route == Route::Movies {
                    self.movie_year
                } else {
                    self.series_year
                };
                for &(yk, label) in YEAR_OPTIONS {
                    let id = if yk.is_empty() { "all" } else { yk };
                    let key = format!("yr-{id}");
                    if let Some(b) = self.ui.bounds(page, &key)
                        && vis(b)
                    {
                        let active = yk == active_year;
                        let fill = if active {
                            0x14263a
                        } else if hov == Some(key.as_str()) {
                            BG_SURFACE_HOVER
                        } else {
                            BG_DARK
                        };
                        let border = if active { 0x38bdf8 } else { BORDER };
                        let ink = if active { 0x38bdf8 } else { INK_SOFT };
                        draw_button(g, b, label, 14., fill, Some(border), ink, 11.0);
                    }
                }
            }

            if let Some(b) = self.ui.bounds(page, "empty_action")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "Browse Movies",
                    8.,
                    if hov == Some("empty_action") {
                        ACCENT_HOVER
                    } else {
                        ACCENT
                    },
                    None,
                    ACCENT_INK,
                    13.0,
                );
            }

            for (id, label) in [("page_prev", "←  Previous"), ("page_next", "Next  →")] {
                if let Some(b) = self.ui.bounds(page, id)
                    && vis(b)
                {
                    draw_button(
                        g,
                        b,
                        label,
                        8.,
                        if hov == Some(id) {
                            BG_SURFACE_HOVER
                        } else {
                            BG_SURFACE
                        },
                        Some(BORDER),
                        INK,
                        12.5,
                    );
                }
            }

            for (i, item) in self.filtered_browse_items().iter().enumerate() {
                let id = format!("bi-{i}");
                if let Some(b) = self.ui.bounds(page, &id)
                    && vis(b)
                {
                    let img_key = format!("p:{}", item.key());
                    let hovered = hov == Some(id.as_str());
                    let saved = self.watchlist.contains(item.kind, item.id);
                    draw_poster_card(g, b, item, &img_key, &self.images, hovered, saved);
                }
            }
        }

        // Details overlays
        if matches!(self.route, Route::Details(_, _)) {
            if let Some(b) = self.ui.bounds(page, "back_btn")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "←  Back",
                    8.,
                    if hov == Some("back_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK,
                    12.5,
                );
            }
            if let Some(b) = self.ui.bounds(page, "detail_hero_canvas")
                && vis(b)
            {
                let bk = self.detail.as_ref().map(|d| format!("db:{}", d.item.key()));
                let pk = self.detail.as_ref().map(|d| format!("dp:{}", d.item.key()));
                let saved = self
                    .detail
                    .as_ref()
                    .is_some_and(|d| self.watchlist.contains(d.item.kind, d.item.id));
                draw_detail_hero(
                    g,
                    b,
                    self.detail.as_ref(),
                    bk.as_deref(),
                    pk.as_deref(),
                    &self.images,
                    hov,
                    saved,
                );
            }
            if let Some(d) = &self.detail {
                if let Some(cb) = self.ui.bounds(page, "collection_panel")
                    && vis(cb)
                {
                    draw_etched_rim(g, cb, 12.);
                }
                for (i, member) in d.cast.iter().enumerate() {
                    let id = format!("cast-{i}");
                    if let Some(b) = self.ui.bounds(page, &id)
                        && vis(b)
                    {
                        let key = format!("av:{}:{i}", d.item.key());
                        draw_cast_card(
                            g,
                            b,
                            member,
                            &key,
                            &self.images,
                            hov == Some(id.as_str()),
                        );
                    }
                }
                if d.item.kind == MediaKind::Tv {
                    for (i, season) in d.seasons.iter().enumerate() {
                        let id = format!("sea-{i}");
                        if let Some(b) = self.ui.bounds(page, &id)
                            && vis(b)
                        {
                            let active = season.season_number == self.selected_season;
                            let fill = if active {
                                BG_ACTIVE
                            } else if hov == Some(id.as_str()) {
                                BG_SURFACE_HOVER
                            } else {
                                BG_SURFACE
                            };
                            let border = if active { ACCENT } else { BORDER };
                            let ink = if active { ACCENT } else { INK_SOFT };
                            draw_button(
                                g,
                                b,
                                &format!("Season {}", season.season_number),
                                17.,
                                fill,
                                Some(border),
                                ink,
                                12.5,
                            );
                        }
                    }

                    for (i, ep) in self.current_episodes().iter().take(36).enumerate() {
                        let id = format!("epi-{i}");
                        if let Some(b) = self.ui.bounds(page, &id)
                            && vis(b)
                        {
                            let key = format!(
                                "ep:{}:{}:{}",
                                d.item.id, self.selected_season, ep.episode_number
                            );
                            let watched = self.watch_history.is_episode_watched(
                                d.item.id,
                                self.selected_season,
                                ep.episode_number,
                            );
                            draw_episode_card(
                                g,
                                b,
                                ep,
                                &key,
                                &self.images,
                                hov == Some(id.as_str()),
                                watched,
                            );
                        }
                    }
                }
                for (i, item) in d.recommendations.iter().enumerate() {
                    let id = format!("rec-{i}");
                    if let Some(b) = self.ui.bounds(page, &id)
                        && vis(b)
                    {
                        let key = format!("p:{}", item.key());
                        let hovered = hov == Some(id.as_str());
                        let saved = self.watchlist.contains(item.kind, item.id);
                        draw_poster_card(g, b, item, &key, &self.images, hovered, saved);
                    }
                }
                for (i, item) in d.similar.iter().enumerate() {
                    let id = format!("sim-{i}");
                    if let Some(b) = self.ui.bounds(page, &id)
                        && vis(b)
                    {
                        let key = format!("p:{}", item.key());
                        let hovered = hov == Some(id.as_str());
                        let saved = self.watchlist.contains(item.kind, item.id);
                        draw_poster_card(g, b, item, &key, &self.images, hovered, saved);
                    }
                }
            }
        }

        // Actor / Person page overlays
        if matches!(self.route, Route::Person(_)) {
            if let Some(b) = self.ui.bounds(page, "person_back_btn")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "←  Back",
                    8.,
                    if hov == Some("person_back_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK,
                    12.5,
                );
            }
            if let Some(b) = self.ui.bounds(page, "person_hero_panel")
                && vis(b)
            {
                draw_etched_rim(g, b, 12.);
            }
            if let Some(b) = self.ui.bounds(page, "person_hero_canvas")
                && vis(b)
            {
                let key = self.person.as_ref().map(|p| format!("per:{}", p.id));
                draw_person_hero(g, b, self.person.as_ref(), key.as_deref(), &self.images);
            }
            if let Some(p) = &self.person {
                for (i, item) in p.credits.iter().enumerate() {
                    let id = format!("pc-{i}");
                    if let Some(b) = self.ui.bounds(page, &id)
                        && vis(b)
                    {
                        let key = format!("p:{}", item.key());
                        let saved = self.watchlist.contains(item.kind, item.id);
                        draw_poster_card(
                            g,
                            b,
                            item,
                            &key,
                            &self.images,
                            hov == Some(id.as_str()),
                            saved,
                        );
                    }
                }
            }
        }

        // Embedded Theater Player overlays & live WebView2 bounds sync
        if let Route::Player(ref target) = self.route {
            if let Some(b) = self.ui.bounds(page, "player_bar")
                && vis(b)
            {
                draw_etched_rim(g, b, 12.);
            }
            if let Some(b) = self.ui.bounds(page, "player_back")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "←  Back",
                    8.,
                    if hov == Some("player_back") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK,
                    12.5,
                );
            }
            if let Some(b) = self.ui.bounds(page, "player_server_btn")
                && vis(b)
            {
                let prov = find_provider(&target.provider_id);
                draw_button(
                    g,
                    b,
                    &format!("⇄  {}", prov.name),
                    8.,
                    if hov == Some("player_server_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK,
                    12.0,
                );
            }
            for (id, label) in [("ep_prev", "‹  Prev"), ("ep_next", "Next  ›")] {
                if let Some(b) = self.ui.bounds(page, id)
                    && vis(b)
                {
                    draw_button(
                        g,
                        b,
                        label,
                        8.,
                        if hov == Some(id) {
                            BG_SURFACE_HOVER
                        } else {
                            BG_SURFACE
                        },
                        Some(BORDER),
                        INK,
                        12.0,
                    );
                }
            }
            if let Some(b) = self.ui.bounds(page, "player_mode_btn")
                && vis(b)
            {
                let lbl = if target.mode == PlayMode::Trailer {
                    "Play Main"
                } else {
                    "Watch Trailer"
                };
                draw_button(
                    g,
                    b,
                    lbl,
                    8.,
                    if hov == Some("player_mode_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_ACTIVE
                    },
                    Some(ACCENT),
                    ACCENT,
                    12.0,
                );
            }
            if let Some(b) = self.ui.bounds(page, "player_ext_btn")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "Browser  ↗",
                    8.,
                    if hov == Some("player_ext_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_DARK
                    },
                    Some(BORDER),
                    INK_SOFT,
                    12.0,
                );
            }
            if let Some(stage) = self.ui.bounds(page, "player_stage") {
                // Stretch embedded video stage cleanly to the bottom of the live window!
                let live_h = (h - stage.y - 20.).max(220.);
                let live_rect = Box2::new(stage.x, stage.y, stage.w, live_h);
                draw_etched_rim(g, live_rect, 14.);
                self.player.borrow_mut().sync_bounds(live_rect);
            }
        }

        // Settings page overlays
        if self.route == Route::Settings {
            if let Some(b) = self.ui.bounds(page, "test_servers_btn")
                && vis(b)
            {
                let lbl = if self.ping_pending > 0 {
                    "Testing…"
                } else {
                    "Test Servers"
                };
                draw_button(
                    g,
                    b,
                    lbl,
                    8.,
                    if hov == Some("test_servers_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK,
                    12.0,
                );
            }
            for p in PROVIDERS {
                let id = format!("prov-{}", p.id);
                if let Some(b) = self.ui.bounds(page, &id)
                    && vis(b)
                {
                    let active = self.settings.provider_id == p.id;
                    let ping = self.server_pings.get(p.id);
                    draw_provider_card(g, b, p, active, hov == Some(id.as_str()), ping);
                }
            }
            for id in ["prefs_panel", "creds_panel", "storage_panel"] {
                if let Some(b) = self.ui.bounds(page, id)
                    && vis(b)
                {
                    draw_etched_rim(g, b, 12.);
                }
            }
            let caret_on = self.caret_timer < 0.52;
            if let Some(b) = self.ui.bounds(page, "settings_rat_input")
                && vis(b)
            {
                let disp = mask_key(&self.rat_draft, self.show_rat);
                let mut sel = self.rat_field.sel;
                sel.clamp(&self.rat_draft);
                let focused = !self.setup_modal_open && self.active_input == ActiveInput::SettingsRat;
                let (xs, sx) = draw_text_input(
                    g,
                    b,
                    &disp,
                    "Paste or type TMDB Read Access Token (Bearer)...",
                    9.,
                    (focused && sel.has_selection()).then(|| sel.range()),
                    sel.cursor,
                    focused,
                    hov == Some("settings_rat_input"),
                    caret_on,
                    self.rat_field.scroll_x.get(),
                );
                *self.rat_field.char_xs.borrow_mut() = xs;
                self.rat_field.scroll_x.set(sx);
            }
            if let Some(b) = self.ui.bounds(page, "settings_api_input")
                && vis(b)
            {
                let disp = mask_key(&self.api_draft, self.show_api);
                let mut sel = self.api_field.sel;
                sel.clamp(&self.api_draft);
                let focused = !self.setup_modal_open && self.active_input == ActiveInput::SettingsApi;
                let (xs, sx) = draw_text_input(
                    g,
                    b,
                    &disp,
                    "Paste or type 32-character TMDB v3 API key...",
                    9.,
                    (focused && sel.has_selection()).then(|| sel.range()),
                    sel.cursor,
                    focused,
                    hov == Some("settings_api_input"),
                    caret_on,
                    self.api_field.scroll_x.get(),
                );
                *self.api_field.char_xs.borrow_mut() = xs;
                self.api_field.scroll_x.set(sx);
            }
            for (id, label) in [
                ("rat_show_btn", if self.show_rat { "Hide" } else { "Show" }),
                ("api_show_btn", if self.show_api { "Hide" } else { "Show" }),
                ("paste_rat_btn", "Paste"),
                ("paste_api_btn", "Paste"),
                ("clear_creds_btn", "Clear"),
            ] {
                if let Some(b) = self.ui.bounds(page, id)
                    && vis(b)
                {
                    draw_button(
                        g,
                        b,
                        label,
                        8.,
                        if hov == Some(id) {
                            BG_SURFACE_HOVER
                        } else {
                            BG_SURFACE
                        },
                        Some(BORDER),
                        if id.ends_with("show_btn") { INK_SOFT } else { INK },
                        12.5,
                    );
                }
            }
            if let Some(b) = self.ui.bounds(page, "save_creds_btn")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "Save Keys",
                    8.,
                    if hov == Some("save_creds_btn") {
                        ACCENT_HOVER
                    } else {
                        ACCENT
                    },
                    None,
                    ACCENT_INK,
                    12.5,
                );
            }
            for (id, on) in [
                ("popups_toggle", self.settings.block_popups),
                ("ads_toggle", self.settings.block_ads),
                ("autoplay_toggle", self.settings.autoplay),
            ] {
                if let Some(b) = self.ui.bounds(page, id)
                    && vis(b)
                {
                    draw_button(
                        g,
                        b,
                        if on { "●  On" } else { "○  Off" },
                        17.,
                        if on { BG_ACTIVE } else { BG_DARK },
                        Some(if on { ACCENT } else { BORDER }),
                        if on { ACCENT } else { INK_SOFT },
                        12.5,
                    );
                }
            }
            for &(code, label) in SUB_LANGS {
                let id = format!("lang-{code}");
                if let Some(b) = self.ui.bounds(page, &id)
                    && vis(b)
                {
                    let active = self.settings.sub_lang == code;
                    let fill = if active {
                        BG_ACTIVE
                    } else if hov == Some(id.as_str()) {
                        BG_SURFACE_HOVER
                    } else {
                        BG_DARK
                    };
                    let border = if active { ACCENT } else { BORDER };
                    let ink = if active { ACCENT } else { INK_SOFT };
                    draw_button(g, b, label, 15., fill, Some(border), ink, 11.5);
                }
            }
            if let Some(b) = self.ui.bounds(page, "clear_cache_btn")
                && vis(b)
            {
                draw_button(
                    g,
                    b,
                    "Clear Cache",
                    8.,
                    if hov == Some("clear_cache_btn") {
                        BG_SURFACE_HOVER
                    } else {
                        BG_SURFACE
                    },
                    Some(BORDER),
                    INK,
                    12.0,
                );
            }
        }

        // Fresh-start TMDB setup modal (viewport-centered over dimmed scrim)
        if self.setup_modal_open && !matches!(self.route, Route::Player(_)) {
            let (view_w, _, _) = self.scroll_metrics(page);
            let geom = setup_modal_geom(view_w, h);
            let rat_disp = mask_key(&self.rat_draft, self.show_rat);
            let api_disp = mask_key(&self.api_draft, self.show_api);
            let mut rsel = self.rat_field.sel;
            rsel.clamp(&self.rat_draft);
            let mut asel = self.api_field.sel;
            asel.clamp(&self.api_draft);
            let r_foc = self.active_input == ActiveInput::ModalRat;
            let a_foc = self.active_input == ActiveInput::ModalApi;
            let ((rxs, rsx), (axs, asx)) = draw_setup_modal(
                g,
                view_w,
                h,
                geom,
                &rat_disp,
                (r_foc && rsel.has_selection()).then(|| rsel.range()),
                rsel.cursor,
                r_foc,
                self.show_rat,
                self.rat_field.scroll_x.get(),
                &api_disp,
                (a_foc && asel.has_selection()).then(|| asel.range()),
                asel.cursor,
                a_foc,
                self.show_api,
                self.api_field.scroll_x.get(),
                hov,
                self.caret_timer < 0.52,
            );
            *self.rat_field.char_xs.borrow_mut() = rxs;
            self.rat_field.scroll_x.set(rsx);
            *self.api_field.char_xs.borrow_mut() = axs;
            self.api_field.scroll_x.set(asx);
        }

        // Auto-dismissing toast notification (bottom-center, always above modal)
        if let Some((ref msg, _)) = self.toast
            && !matches!(self.route, Route::Player(_))
        {
            let (view_w, _, _) = self.scroll_metrics(page);
            draw_toast(g, view_w, h, msg);
        }

        // Hover-reveal right-edge scrollbar (also visible while dragging)
        if !self.setup_modal_open
            && !matches!(self.route, Route::Player(_))
            && (self.scrollbar_hover || self.scrollbar_drag.is_some())
        {
            let (view_w, page_h, scroll_y) = self.scroll_metrics(page);
            if let Some(geom) = scrollbar_geom(view_w, h, page_h, scroll_y) {
                draw_scrollbar(g, geom, self.scrollbar_thumb_hot, self.scrollbar_drag.is_some());
            }
        }

        g.end()
    }
}

impl SprigMovies {
    /// Exact `(view_w, page_h, scroll_y)` derived purely from public `Viewer::bounds()`.
    fn scroll_metrics(&self, page: &Page) -> (f32, f32, f32) {
        if let Some(tb) = self.ui.bounds(page, "topbar_glass") {
            let (pad_x, pad_top, pad_bot) = if tb.w >= 1550. {
                (44., 20., 48.)
            } else if tb.w >= 1200. {
                (36., 20., 44.)
            } else {
                (26., 16., 36.)
            };
            let view_w = (tb.w + pad_x * 2.).max(360.);
            let scroll_y = (pad_top - tb.y).max(0.);
            let page_h = self
                .ui
                .bounds(page, "page_footer")
                .map(|fb| (fb.y + fb.h + pad_bot + scroll_y).max(self.last_h))
                .unwrap_or(self.page_h.max(self.last_h));
            (view_w, page_h, scroll_y)
        } else {
            (self.last_w.max(360.), self.page_h.max(self.last_h), self.scroll_y)
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    sprig_native::compact::run(SprigMovies::new(), "  Sprig Movies", Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_layout_all_routes() {
        let (g, _) = Graphics::mapped_bitmap(1040, 700).expect("mapped bitmap");
        let mut app = SprigMovies::new();
        let sample = MediaItem {
            id: 42,
            kind: MediaKind::Movie,
            title: "Sample Film".into(),
            overview: "A test overview for clean modern OTT layout checks.".into(),
            poster_path: None,
            backdrop_path: None,
            release_date: "2026-01-01".into(),
            vote_average: 8.6,
            genre_ids: vec![28, 878],
        };
        app.home = Some(HomeBundle {
            trending: vec![sample.clone(); 5],
            popular_movies: vec![sample.clone(); 5],
            top_series: vec![sample.clone(); 5],
            upcoming_movies: vec![sample.clone(); 5],
        });
        app.browse = PagedList {
            page: 1,
            total_pages: 3,
            total_results: 60,
            items: vec![sample.clone(); 10],
        };
        app.detail = Some(MediaDetail {
            item: sample.clone(),
            tagline: "Beyond the glass horizon.".into(),
            runtime_minutes: Some(128),
            number_of_seasons: None,
            number_of_episodes: None,
            status: "Released".into(),
            original_language: "EN".into(),
            vote_count: 1500,
            genres: vec!["Action".into(), "Sci-Fi".into()],
            collection: Some(tmdb::CollectionInfo {
                name: "Sample Trilogy".into(),
            }),
            trailer_key: Some("dQw4w9WgXcQ".into()),
            cast: vec![tmdb::CastMember {
                id: 1,
                name: "Ada Lovelace".into(),
                character: "Lead".into(),
                profile_path: None,
            }],
            seasons: Vec::new(),
            recommendations: vec![sample.clone()],
            similar: vec![sample],
        });

        // Verify fresh-start modal renders cleanly with zero panics and key inputs exist on Settings.
        app.setup_modal_open = true;
        app.route = Route::Home;
        app.refresh_state();
        app.sync();
        let modal_page = app.layout(&g, 1040, 700.).expect("modal layout");
        app.paint(&g, &modal_page, 700.).expect("modal paint");
        app.setup_modal_open = false;

        for route in [
            Route::Home,
            Route::Movies,
            Route::Series,
            Route::Search,
            Route::Watchlist,
            Route::Settings,
            Route::Details(MediaKind::Movie, 42),
            Route::Person(1),
        ] {
            app.route = route.clone();
            app.refresh_state();
            app.sync();
            let page = app.layout(&g, 1040, 700.).expect("layout");
            app.paint(&g, &page, 700.).expect("paint");
            assert!(app.ui.bounds(&page, "topbar_glass").is_some(), "missing topbar on {route:?}");
            match route {
                Route::Home => {
                    assert!(app.ui.bounds(&page, "home_hero_canvas").is_some());
                    assert!(app.ui.bounds(&page, "ht-0").is_some());
                }
                Route::Movies | Route::Series => {
                    assert!(app.ui.bounds(&page, "bi-0").is_some());
                    assert!(app.ui.bounds(&page, "cat-popular").is_some());
                }
                Route::Settings => {
                    assert!(app.ui.bounds(&page, "settings_rat_input").is_some());
                    assert!(app.ui.bounds(&page, "settings_api_input").is_some());
                    assert!(app.ui.bounds(&page, "save_creds_btn").is_some());
                }
                Route::Details(_, _) | Route::Player(_) => {
                    assert!(app.ui.bounds(&page, "detail_hero_canvas").is_some());
                    assert!(app.ui.bounds(&page, "cast-0").is_some());
                    assert!(app.ui.bounds(&page, "rec-0").is_some());
                }
                _ => {}
            }
        }
    }

    #[test]
    #[ignore]
    fn render_key_setup_preview() {
        let out_dir = std::path::PathBuf::from(
            r"C:\Users\indom\.gemini\antigravity\brain\7917303c-d842-4c08-b205-2e1958437d95\scratch",
        );
        let _ = std::fs::create_dir_all(&out_dir);
        let (g, bmp) = Graphics::mapped_bitmap(1280, 760).expect("mapped bitmap");
        let mut app = SprigMovies::new();
        app.client = None;
        app.notice = "No TMDB key configured. Open Settings to paste your TMDB Read Access Token or API Key.".into();
        app.setup_modal_open = true;
        app.active_input = ActiveInput::ModalRat;
        app.rat_draft = "sample_token_preview_value".into();
        app.show_rat = true;
        app.rat_field.sel.anchor = 7;
        app.rat_field.sel.cursor = 12;
        app.refresh_state();
        app.sync();
        let page = app.layout(&g, 1280, 760.).expect("layout");
        app.last_h = 760.;
        app.paint(&g, &page, 760.).expect("paint");
        save_wic_png(&bmp, 1280, 760, &out_dir.join("preview_setup_modal.png"));

        app.setup_modal_open = false;
        app.route = Route::Home;
        app.refresh_state();
        app.sync();
        let page_h = app.layout(&g, 1280, 760.).expect("home banner layout");
        app.paint(&g, &page_h, 760.).expect("home banner paint");
        save_wic_png(&bmp, 1280, 760, &out_dir.join("preview_notice_banner.png"));

        app.route = Route::Settings;
        app.active_input = ActiveInput::SettingsApi;
        app.api_draft = "abcdef1234567890abcdef1234567890".into();
        app.show_api = true;
        app.api_field.sel.anchor = 0;
        app.api_field.sel.cursor = 6;
        app.refresh_state();
        app.sync();
        let page_s = app.layout(&g, 1280, 760.).expect("settings layout");
        app.scroll_by(&page_s, 760., -900.);
        app.paint(&g, &page_s, 760.).expect("settings paint");
        save_wic_png(&bmp, 1280, 760, &out_dir.join("preview_settings_keys.png"));
    }

    #[test]
    #[ignore]
    fn render_visual_preview() {
        let mut app = SprigMovies::new();
        let client = app.client.clone().expect("TMDB credentials");
        let home = client.home().expect("home fetch");
        app.home = Some(home);
        app.queue_visible_images();
        let wake = Arc::new(|| {});
        app.images.start_workers(wake);
        for _ in 0..80 {
            app.images.drain();
            if let Some(hero) = app.current_hero()
                && app.images.get_cover(&format!("hb:{}", hero.key()), 988., 368.).is_some()
                && app
                    .home
                    .as_ref()
                    .unwrap()
                    .trending
                    .iter()
                    .take(5)
                    .all(|m| app.images.get_cover(&format!("p:{}", m.key()), 184., 266.).is_some())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        let out_dir = std::path::PathBuf::from(
            r"C:\Users\indom\.gemini\antigravity\brain\7917303c-d842-4c08-b205-2e1958437d95\scratch",
        );
        let _ = std::fs::create_dir_all(&out_dir);

        // 1040x820 Home
        let (g, bmp) = Graphics::mapped_bitmap(1040, 820).expect("mapped bitmap");
        app.route = Route::Home;
        app.refresh_state();
        app.sync();
        let page = app.layout(&g, 1040, 820.).expect("layout");
        app.last_h = 820.;
        // Hover right edge so scrollbar appears in preview!
        app.pointer(&page, 1032., 200.);
        app.paint(&g, &page, 820.).expect("paint");
        save_wic_png(&bmp, 1040, 820, &out_dir.join("preview_home.png"));

        // 1920x1080 Fullscreen Home
        let (g_hd, bmp_hd) = Graphics::mapped_bitmap(1920, 1080).expect("hd mapped bitmap");
        app.ui.invalidate();
        let page_hd = app.layout(&g_hd, 1920, 1080.).expect("hd layout");
        app.last_h = 1080.;
        app.pointer(&page_hd, 1912., 300.);
        app.paint(&g_hd, &page_hd, 1080.).expect("hd paint");
        save_wic_png(&bmp_hd, 1920, 1080, &out_dir.join("preview_home_1080p.png"));

        // Details page (1920x1080)
        let hero = app.current_hero().cloned().unwrap();
        let detail = client.detail(hero.kind, hero.id).expect("detail fetch");
        app.route = Route::Details(hero.kind, hero.id);
        app.detail = Some(detail);
        app.queue_visible_images();
        for _ in 0..80 {
            app.images.drain();
            if let Some(d) = &app.detail
                && app.images.get_cover(&format!("db:{}", d.item.key()), 1280., 460.).is_some()
                && app.images.get_cover(&format!("dp:{}", d.item.key()), 260., 390.).is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        app.refresh_state();
        app.sync();
        let page_d = app.layout(&g_hd, 1920, 1080.).expect("detail layout");
        app.paint(&g_hd, &page_d, 1080.).expect("detail paint");
        save_wic_png(&bmp_hd, 1920, 1080, &out_dir.join("preview_details_1080p.png"));

        // Theater Player layout preview (1920x1080, without spinning up live WebView2 in test)
        let target = PlayerTarget {
            kind: MediaKind::Tv,
            id: 1399,
            title: "Sample Series Showcase".into(),
            mode: PlayMode::Main,
            provider_id: "vidsrc_sh".into(),
            season: 1,
            episode: 3,
            max_seasons: 3,
            episode_counts: vec![(1, 10)],
            trailer_key: Some("dQw4w9WgXcQ".into()),
        };
        app.route = Route::Player(target);
        app.refresh_state();
        app.sync();
        let page_p = app.layout(&g_hd, 1920, 1080.).expect("player layout");
        app.paint(&g_hd, &page_p, 1080.).expect("player paint");
        save_wic_png(&bmp_hd, 1920, 1080, &out_dir.join("preview_player_1080p.png"));

        // Series Detail with Season selector + Episodes grid + blinking search caret!
        let tv = app
            .home
            .as_ref()
            .and_then(|h| h.top_series.first())
            .cloned()
            .unwrap();
        let tv_detail = client.detail(MediaKind::Tv, tv.id).expect("tv detail");
        let s1 = tv_detail.seasons.first().map(|s| s.season_number).unwrap_or(1);
        let eps = client.season_episodes(tv.id, s1).expect("season episodes");
        app.route = Route::Details(MediaKind::Tv, tv.id);
        app.detail = Some(tv_detail);
        app.selected_season = s1;
        app.season_cache.insert((tv.id, s1), eps);
        app.queue_visible_images();
        for _ in 0..80 {
            app.images.drain();
            if app.images.get_cover(&format!("db:tv-{}", tv.id), 1280., 448.).is_some()
                && app.images.get_cover(&format!("ep:{}:{s1}:1", tv.id), 146., 82.).is_some()
                && app.images.get_cover(&format!("ep:{}:{s1}:2", tv.id), 146., 82.).is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        app.state.query = "Breaking".into();
        app.refresh_state();
        app.sync();
        let page_tv = app.layout(&g_hd, 1920, 1180.).expect("tv layout");
        if let Some(sb) = app.ui.bounds(&page_tv, "search_input") {
            app.focus_at(&page_tv, sb.x + 12., sb.y + 12.);
        }
        app.caret_timer = 0.0;
        let (g_tv, bmp_tv) = Graphics::mapped_bitmap(1920, 1180).expect("tv bmp");
        let page_tv = app.layout(&g_tv, 1920, 1180.).expect("tv layout 2");
        app.paint(&g_tv, &page_tv, 1180.).expect("tv paint");
        save_wic_png(&bmp_tv, 1920, 1180, &out_dir.join("preview_series_episodes.png"));

        // Settings page preview (1920x1080)
        app.route = Route::Settings;
        app.refresh_state();
        app.sync();
        let page_s = app.layout(&g_hd, 1920, 1080.).expect("settings layout");
        app.paint(&g_hd, &page_s, 1080.).expect("settings paint");
        save_wic_png(&bmp_hd, 1920, 1080, &out_dir.join("preview_settings.png"));

        // Scrolled down to inspect Season selector tabs & 16:9 Episode cards!
        app.scroll_by(&page_tv, 1180., -900.);
        app.paint(&g_tv, &page_tv, 1180.).expect("tv paint scrolled");
        save_wic_png(&bmp_tv, 1920, 1180, &out_dir.join("preview_series_episodes_grid.png"));
    }

    fn save_wic_png(
        bmp: &windows::Win32::Graphics::Imaging::IWICBitmap,
        w: u32,
        h: u32,
        path: &std::path::Path,
    ) {
        use windows::Win32::Graphics::Imaging::WICBitmapLockRead;
        unsafe {
            let lock = bmp.Lock(std::ptr::null(), WICBitmapLockRead.0 as u32).unwrap();
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            lock.GetDataPointer(&mut len, &mut ptr).unwrap();
            let slice = std::slice::from_raw_parts(ptr, len as usize);
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for i in 0..(w * h) as usize {
                let s = i * 4;
                rgba[s] = slice[s + 2];
                rgba[s + 1] = slice[s + 1];
                rgba[s + 2] = slice[s];
                rgba[s + 3] = 255;
            }
            image::save_buffer(path, &rgba, w, h, image::ColorType::Rgba8).unwrap();
        }
    }
}
