use crate::{
    images::{GlassRect, ImageStore},
    settings::EmbedProvider,
    tmdb::{CastMember, EpisodeInfo, MediaDetail, MediaItem, MediaKind, PersonDetail, genre_name},
};
use sprig_native::graphics::{Box2, Graphics};

pub const BG_SURFACE: u32 = 0x131926;
pub const BG_SURFACE_HOVER: u32 = 0x1d273b;
pub const BG_DARK: u32 = 0x0d121c;
pub const BG_ACTIVE: u32 = 0x103322;
pub const BORDER: u32 = 0x2b384f;
pub const BORDER_SOFT: u32 = 0x232e42;
pub const BORDER_HOVER: u32 = 0x22c55e;
pub const ACCENT: u32 = 0x22c55e;
pub const ACCENT_HOVER: u32 = 0x16a34a;
pub const ACCENT_INK: u32 = 0x052012;
pub const CYAN: u32 = 0x38bdf8;
pub const VIOLET: u32 = 0xc084fc;
pub const GOLD: u32 = 0xfbbf24;
pub const INK: u32 = 0xf8fafc;
pub const INK_SOFT: u32 = 0xcbd5e1;
pub const INK_MUTED: u32 = 0x8596ad;

#[derive(Clone, Copy, Debug)]
pub struct HeroButtons {
    pub details: Box2,
    pub watchlist: Box2,
    pub prev: Box2,
    pub next: Box2,
}

#[derive(Clone, Copy, Debug)]
pub struct DetailButtons {
    pub play: Box2,
    pub trailer: Option<Box2>,
    pub watchlist: Box2,
    pub tmdb: Box2,
}

/// Shared live geometry for the semi-opaque smoked-glass HUD inside the Home Hero.
pub fn hero_hud_rect(b: Box2) -> GlassRect {
    let pad = (b.h * 0.068).clamp(20., 34.);
    let w = (b.w * 0.48).clamp(380., 620.).min((b.w - pad * 2. - 96.).max(260.));
    let h = (b.h * 0.72).clamp(246., 312.).min(b.h - pad * 2.);
    GlassRect {
        x: pad,
        y: b.h - pad - h,
        w,
        h,
        r: 16.,
    }
}

/// Shared live geometry for the semi-opaque smoked-glass deck inside the Details Hero.
pub fn detail_poster_box(b: Box2) -> Box2 {
    let pad = (b.h * 0.085).clamp(22., 34.);
    let ph = (b.h - pad * 2.).max(140.);
    let pw = ph * (2.0 / 3.0);
    Box2::new(b.x + pad, b.y + pad, pw, ph)
}

pub fn detail_deck_rect(b: Box2) -> GlassRect {
    let poster = detail_poster_box(b);
    let pad = poster.y - b.y;
    let gap = (b.w * 0.024).clamp(18., 30.);
    let x = (poster.x - b.x) + poster.w + gap;
    let avail = (b.w - x - pad).max(260.);
    let w = avail.min(620.);
    GlassRect {
        x,
        y: pad,
        w,
        h: poster.h,
        r: 16.,
    }
}

/// Shared pixel-exact hit geometry for floating hero buttons.
pub fn hero_buttons(b: Box2) -> HeroButtons {
    let hud = hero_hud_rect(b);
    let hx = b.x + hud.x;
    let hy = b.y + hud.y;
    let by = hy + hud.h - 58.;
    let details = Box2::new(hx + 24., by, 148., 38.);
    let watchlist = Box2::new(details.x + details.w + 12., by, 138., 38.);
    let pad_r = (b.h * 0.068).clamp(20., 34.);
    let next = Box2::new(b.x + b.w - pad_r - 38., b.y + b.h - pad_r - 38., 38., 38.);
    let prev = Box2::new(next.x - 46., next.y, 38., 38.);
    HeroButtons {
        details,
        watchlist,
        prev,
        next,
    }
}

/// Shared pixel-exact hit geometry for details hero buttons.
pub fn detail_buttons(b: Box2, has_trailer: bool) -> DetailButtons {
    let deck = detail_deck_rect(b);
    let dx = b.x + deck.x + 26.;
    let by = b.y + deck.y + deck.h - 60.;
    let gap = 10.;
    let mut x = dx;
    let play = Box2::new(x, by, 134., 38.);
    x += play.w + gap;
    let trailer = if has_trailer {
        let r = Box2::new(x, by, 96., 38.);
        x += r.w + gap;
        Some(r)
    } else {
        None
    };
    let watchlist = Box2::new(x, by, 136., 38.);
    x += watchlist.w + gap;
    let tmdb = Box2::new(x, by, 96., 38.);
    DetailButtons {
        play,
        trailer,
        watchlist,
        tmdb,
    }
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", collected.trim_end())
    } else {
        collected
    }
}

pub fn wrap_lines(
    g: &Graphics,
    text: &str,
    size: f32,
    bold: bool,
    max_w: f32,
    max_lines: usize,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        let (w, _) = g.measure(&candidate, size, bold);
        if w <= max_w || current.is_empty() {
            current = candidate;
        } else {
            lines.push(current);
            if lines.len() >= max_lines {
                if let Some(last) = lines.last_mut() {
                    *last = format!("{}…", last.trim_end_matches([',', '.', ' ']));
                }
                return lines;
            }
            current = word.to_string();
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    lines
}

pub fn draw_button(
    g: &Graphics,
    b: Box2,
    label: &str,
    radius: f32,
    fill: u32,
    border: Option<u32>,
    text_color: u32,
    size: f32,
) {
    g.panel(b, radius, Some(fill), border, 1.0);
    g.text(b, label, size, true, text_color, 0.5);
}

pub fn draw_etched_rim(g: &Graphics, b: Box2, radius: f32) {
    g.panel(b, radius, None, Some(BORDER), 1.0);
    if b.w > radius * 2. + 4. {
        g.rect(
            Box2::new(b.x + radius, b.y + 1., b.w - radius * 2., 1.),
            0.,
            0x3c4f6e,
            None,
        );
    }
}

pub fn draw_brand_mark(g: &Graphics, b: Box2, hovered: bool) {
    let badge = Box2::new(b.x + 2., b.y + 4., 28., 28.);
    g.panel(
        badge,
        7.,
        Some(if hovered { ACCENT_HOVER } else { ACCENT }),
        None,
        0.,
    );
    g.text(badge, "▶", 11.5, true, ACCENT_INK, 0.5);
    g.text(
        Box2::new(b.x + 38., b.y, 58., b.h),
        "SPRIG",
        18.0,
        true,
        INK,
        0.0,
    );
    g.text(
        Box2::new(b.x + 94., b.y + 1., 58., b.h),
        "MOVIES",
        13.0,
        true,
        ACCENT,
        0.0,
    );
}

pub fn draw_poster_card(
    g: &Graphics,
    b: Box2,
    item: &MediaItem,
    img_key: &str,
    images: &ImageStore,
    hovered: bool,
    in_watchlist: bool,
) {
    // Optional custom top-left badge override (used by Continue Watching shelf).
    draw_poster_card_with_badge(g, b, item, img_key, images, hovered, in_watchlist, None);
}

pub fn draw_poster_card_with_badge(
    g: &Graphics,
    b: Box2,
    item: &MediaItem,
    img_key: &str,
    images: &ImageStore,
    hovered: bool,
    in_watchlist: bool,
    badge_override: Option<&str>,
) {

    let lift = if hovered { -3.0 } else { 0.0 };
    let cb = Box2::new(b.x, b.y + lift, b.w, b.h);

    if let Some(img) = images.get_cover(img_key, cb.w, cb.h) {
        let _ = g.preview(cb, img.w, img.h, &img.bgra);
        if hovered {
            g.panel(cb, 14., None, Some(BORDER_HOVER), 2.0);
        }
    } else {
        g.panel(
            cb,
            14.,
            Some(if hovered { BG_SURFACE_HOVER } else { BG_SURFACE }),
            Some(if hovered { BORDER_HOVER } else { BORDER_SOFT }),
            if hovered { 2.0 } else { 1.0 },
        );
        g.text(cb, "Loading…", 11.5, false, INK_MUTED, 0.5);
    }

    // Smoked top-left badge (Resume/S01·E02 on Continue Watching, or Star Rating)
    if let Some(custom) = badge_override {
        let badge = Box2::new(cb.x + 9., cb.y + 9., 64., 22.);
        g.panel(badge, 6., Some(BG_ACTIVE), Some(ACCENT), 1.0);
        g.text(badge, custom, 10.0, true, ACCENT, 0.5);
    } else if item.vote_average > 0.0 {
        let badge = Box2::new(cb.x + 9., cb.y + 9., 50., 22.);
        g.panel(badge, 6., Some(BG_DARK), Some(BORDER), 1.0);
        g.text(
            badge,
            &format!("★ {:.1}", item.vote_average),
            11.0,
            true,
            GOLD,
            0.5,
        );
    }

    // Saved badge (top-right)
    if in_watchlist {
        let mark = Box2::new(cb.x + cb.w - 31., cb.y + 9., 22., 22.);
        g.panel(mark, 11., Some(ACCENT), None, 0.);
        g.text(mark, "✓", 11.5, true, ACCENT_INK, 0.5);
    }

    // Crisp title & meta inside the pixel-locked smoked glass footer (58px bottom band)
    let foot_y = cb.y + cb.h - 58.;
    let max_chars = ((cb.w - 22.) / 7.2).floor().clamp(10., 28.) as usize;
    g.text(
        Box2::new(cb.x + 11., foot_y + 7., cb.w - 22., 22.),
        &truncate(&item.title, max_chars),
        13.0,
        true,
        INK,
        0.0,
    );

    let year = item.year();
    let kind_color = match item.kind {
        MediaKind::Movie => CYAN,
        MediaKind::Tv => VIOLET,
    };
    g.text(
        Box2::new(cb.x + 11., foot_y + 31., cb.w - 78., 18.),
        if year.is_empty() { "TBA" } else { year },
        11.0,
        false,
        INK_SOFT,
        0.0,
    );
    let pill = Box2::new(cb.x + cb.w - 60., foot_y + 30., 50., 18.);
    g.panel(pill, 4., Some(0x161f30), Some(BORDER), 1.0);
    g.text(pill, item.kind.label(), 9.2, true, kind_color, 0.5);
}

pub fn draw_home_hero(
    g: &Graphics,
    b: Box2,
    item: Option<&MediaItem>,
    backdrop_key: Option<&str>,
    images: &ImageStore,
    hovered_part: Option<&str>,
    in_watchlist: bool,
    slide_index: usize,
    slide_count: usize,
) {
    let hud = hero_hud_rect(b);
    if let Some(key) = backdrop_key
        && let Some(img) = images.get_cover_with_glass(key, b.w, b.h, Some(hud))
    {
        let _ = g.preview(b, img.w, img.h, &img.bgra);
    } else {
        g.panel(b, 18., Some(BG_SURFACE), Some(BORDER_SOFT), 1.0);
    }

    let Some(item) = item else {
        g.text(b, "Loading featured showcase…", 16.0, true, INK_SOFT, 0.5);
        return;
    };

    let hx = b.x + hud.x;
    let hy = b.y + hud.y;
    let left = hx + 24.;
    let max_w = (hud.w - 48.).max(200.);
    let title_sz = if hud.h >= 290. { 31.0 } else { 27.5 };
    let body_sz = if hud.h >= 290. { 13.5 } else { 12.8 };
    let btns = hero_buttons(b);

    // Eyebrow pills
    let tag = Box2::new(left, hy + 20., 114., 23.);
    g.panel(tag, 5., Some(BG_ACTIVE), Some(ACCENT), 1.0);
    g.text(
        tag,
        &format!("TRENDING #{}", slide_index + 1),
        9.8,
        true,
        ACCENT,
        0.5,
    );

    if item.vote_average > 0.0 {
        let rate = Box2::new(tag.x + tag.w + 8., tag.y, 62., 23.);
        g.panel(rate, 5., Some(0x161c28), Some(0x3f3723), 1.0);
        g.text(
            rate,
            &format!("★ {:.1}", item.vote_average),
            10.8,
            true,
            GOLD,
            0.5,
        );
    }

    let kind_color = match item.kind {
        MediaKind::Movie => CYAN,
        MediaKind::Tv => VIOLET,
    };
    let kpill = Box2::new(tag.x + tag.w + 78., tag.y, 60., 23.);
    g.panel(kpill, 5., Some(0x161c28), Some(BORDER), 1.0);
    g.text(kpill, item.kind.label(), 9.8, true, kind_color, 0.5);

    // Bold title
    let title_lines = wrap_lines(g, &item.title, title_sz, true, max_w, 2);
    let mut ty = hy + 54.;
    for line in &title_lines {
        g.text(
            Box2::new(left, ty, max_w, title_sz + 8.),
            line,
            title_sz,
            true,
            INK,
            0.0,
        );
        ty += title_sz + 5.;
    }

    // Metadata
    let mut meta_parts = Vec::new();
    if !item.year().is_empty() {
        meta_parts.push(item.year().to_string());
    }
    for gid in item.genre_ids.iter().take(3) {
        if let Some(name) = genre_name(*gid) {
            meta_parts.push(name.to_string());
        }
    }
    if !meta_parts.is_empty() {
        g.text(
            Box2::new(left, ty + 1., max_w, 20.),
            &meta_parts.join("  ·  "),
            12.5,
            true,
            0x86efac,
            0.0,
        );
        ty += 25.;
    }

    // Synopsis snippet
    let overview_lines = wrap_lines(g, &item.overview, body_sz, false, max_w, 3);
    ty += 3.;
    for line in &overview_lines {
        if ty + 19. > btns.details.y - 10. {
            break;
        }
        g.text(
            Box2::new(left, ty, max_w, 20.),
            line,
            body_sz,
            false,
            0xd2dce9,
            0.0,
        );
        ty += body_sz + 5.5;
    }

    // Action buttons inside the smoked glass HUD
    draw_button(
        g,
        btns.details,
        "▶  View Details",
        9.,
        if hovered_part == Some("hero_details") {
            ACCENT_HOVER
        } else {
            ACCENT
        },
        None,
        ACCENT_INK,
        13.0,
    );

    let (w_fill, w_border, w_ink, w_lbl) = if in_watchlist {
        (
            if hovered_part == Some("hero_watch") {
                0x17452e
            } else {
                BG_ACTIVE
            },
            ACCENT,
            ACCENT,
            "✓  In Watchlist",
        )
    } else {
        (
            if hovered_part == Some("hero_watch") {
                BG_SURFACE_HOVER
            } else {
                0x1a2335
            },
            BORDER,
            INK,
            "+  Watchlist",
        )
    };
    draw_button(g, btns.watchlist, w_lbl, 9., w_fill, Some(w_border), w_ink, 13.0);

    // Carousel controls
    if slide_count > 1 {
        draw_button(
            g,
            btns.prev,
            "‹",
            19.,
            if hovered_part == Some("hero_prev") {
                BG_SURFACE_HOVER
            } else {
                BG_DARK
            },
            Some(BORDER),
            INK,
            19.0,
        );
        draw_button(
            g,
            btns.next,
            "›",
            19.,
            if hovered_part == Some("hero_next") {
                BG_SURFACE_HOVER
            } else {
                BG_DARK
            },
            Some(BORDER),
            INK,
            19.0,
        );

        let dot_w = 18.;
        let gap = 6.;
        let total_w = slide_count as f32 * dot_w + (slide_count - 1) as f32 * gap;
        let dx0 = btns.next.x + btns.next.w - total_w;
        let dy = btns.prev.y - 16.;
        for i in 0..slide_count {
            let active = i == slide_index;
            let bar = Box2::new(dx0 + i as f32 * (dot_w + gap), dy, dot_w, 4.);
            g.panel(
                bar,
                2.,
                Some(if active { ACCENT } else { 0x45536b }),
                None,
                0.,
            );
        }
    }
}

pub fn draw_detail_hero(
    g: &Graphics,
    b: Box2,
    detail: Option<&MediaDetail>,
    backdrop_key: Option<&str>,
    poster_key: Option<&str>,
    images: &ImageStore,
    hovered_part: Option<&str>,
    in_watchlist: bool,
) {
    let deck = detail_deck_rect(b);
    if let Some(key) = backdrop_key
        && let Some(img) = images.get_cover_with_glass(key, b.w, b.h, Some(deck))
    {
        let _ = g.preview(b, img.w, img.h, &img.bgra);
    } else {
        g.panel(b, 18., Some(BG_SURFACE), Some(BORDER_SOFT), 1.0);
    }

    let Some(detail) = detail else {
        g.text(b, "Loading details…", 16.0, true, INK_SOFT, 0.5);
        return;
    };

    let poster = detail_poster_box(b);
    if let Some(key) = poster_key
        && let Some(img) = images.get_cover(key, poster.w, poster.h)
    {
        let _ = g.preview(poster, img.w, img.h, &img.bgra);
    } else {
        g.panel(poster, 14., Some(BG_SURFACE), Some(BORDER), 1.0);
        g.text(poster, "No poster", 12.5, false, INK_MUTED, 0.5);
    }

    let tx = b.x + deck.x + 26.;
    let max_w = (deck.w - 52.).max(180.);
    let title_sz = if deck.h >= 340. { 32.0 } else { 29.0 };
    let badge_y = b.y + deck.y + 22.;

    let kind_color = match detail.item.kind {
        MediaKind::Movie => CYAN,
        MediaKind::Tv => VIOLET,
    };
    let kbox = Box2::new(tx, badge_y, 68., 23.);
    g.panel(kbox, 5., Some(0x161c28), Some(kind_color), 1.0);
    g.text(kbox, detail.item.kind.label(), 9.8, true, kind_color, 0.5);

    let mut bx = kbox.x + kbox.w + 8.;
    if detail.item.vote_average > 0.0 {
        let rbox = Box2::new(bx, badge_y, 122., 23.);
        g.panel(rbox, 5., Some(0x161c28), Some(0x3f3723), 1.0);
        g.text(
            rbox,
            &format!(
                "★ {:.1}  ·  {}",
                detail.item.vote_average,
                short_count(detail.vote_count)
            ),
            10.8,
            true,
            GOLD,
            0.5,
        );
        bx += rbox.w + 8.;
    }
    if !detail.status.is_empty() {
        let sbox = Box2::new(bx, badge_y, 98., 23.);
        g.panel(sbox, 5., Some(BG_ACTIVE), Some(ACCENT), 1.0);
        g.text(sbox, &detail.status.to_uppercase(), 9.5, true, ACCENT, 0.5);
    }

    let title_lines = wrap_lines(g, &detail.item.title, title_sz, true, max_w, 2);
    let mut y = badge_y + 38.;
    for line in &title_lines {
        g.text(
            Box2::new(tx, y, max_w, title_sz + 8.),
            line,
            title_sz,
            true,
            INK,
            0.0,
        );
        y += title_sz + 6.;
    }

    if !detail.tagline.trim().is_empty() {
        let tl = truncate(&detail.tagline, ((max_w / 7.1) as usize).clamp(24, 84));
        g.text(
            Box2::new(tx, y + 2., max_w, 22.),
            &tl,
            13.5,
            false,
            0xa8bdd6,
            0.0,
        );
        y += 28.;
    }

    let mut meta = Vec::new();
    if !detail.item.year().is_empty() {
        meta.push(detail.item.year().to_string());
    }
    if let Some(min) = detail.runtime_minutes {
        if min >= 60 {
            meta.push(format!("{}h {}m", min / 60, min % 60));
        } else {
            meta.push(format!("{min}m"));
        }
    }
    if let Some(seasons) = detail.number_of_seasons {
        meta.push(format!(
            "{seasons} Season{}",
            if seasons == 1 { "" } else { "s" }
        ));
    }
    if !detail.original_language.is_empty() {
        meta.push(detail.original_language.clone());
    }
    if !meta.is_empty() {
        g.text(
            Box2::new(tx, y + 2., max_w, 22.),
            &meta.join("  ·  "),
            13.0,
            true,
            0x86efac,
            0.0,
        );
        y += 32.;
    }

    let mut gx = tx;
    for genre in detail.genres.iter().take(4) {
        let (gw, _) = g.measure(genre, 11.5, true);
        let cw = (gw + 22.).max(60.);
        if gx + cw > b.x + deck.x + deck.w - 22. {
            break;
        }
        let chip = Box2::new(gx, y, cw, 25.);
        g.panel(chip, 12.5, Some(0x182132), Some(BORDER), 1.0);
        g.text(chip, genre, 11.5, true, INK_SOFT, 0.5);
        gx += cw + 8.;
    }

    let btns = detail_buttons(b, detail.trailer_key.is_some());
    draw_button(
        g,
        btns.play,
        "▶  Play Now",
        9.,
        if hovered_part == Some("detail_play") {
            ACCENT_HOVER
        } else {
            ACCENT
        },
        None,
        ACCENT_INK,
        13.0,
    );

    if let Some(tb) = btns.trailer {
        draw_button(
            g,
            tb,
            "Trailer",
            9.,
            if hovered_part == Some("detail_trailer") {
                BG_SURFACE_HOVER
            } else {
                0x1a2335
            },
            Some(BORDER),
            INK,
            12.5,
        );
    }

    let (w_fill, w_border, w_ink, w_lbl) = if in_watchlist {
        (
            if hovered_part == Some("detail_watch") {
                0x17452e
            } else {
                BG_ACTIVE
            },
            ACCENT,
            ACCENT,
            "✓  Watchlist",
        )
    } else {
        (
            if hovered_part == Some("detail_watch") {
                BG_SURFACE_HOVER
            } else {
                0x1a2335
            },
            BORDER,
            INK,
            "+  Watchlist",
        )
    };
    draw_button(g, btns.watchlist, w_lbl, 9., w_fill, Some(w_border), w_ink, 12.5);

    draw_button(
        g,
        btns.tmdb,
        "TMDB  ↗",
        9.,
        if hovered_part == Some("detail_tmdb") {
            BG_SURFACE_HOVER
        } else {
            0x141c2b
        },
        Some(BORDER),
        INK_SOFT,
        12.5,
    );
}

pub fn draw_cast_card(
    g: &Graphics,
    b: Box2,
    member: &CastMember,
    img_key: &str,
    images: &ImageStore,
    hovered: bool,
) {
    g.panel(
        b,
        14.,
        Some(if hovered { BG_SURFACE_HOVER } else { BG_SURFACE }),
        None,
        0.,
    );
    if hovered {
        g.panel(b, 14., None, Some(ACCENT), 1.6);
    } else {
        draw_etched_rim(g, b, 14.);
    }
    let avatar_s = (b.h * 0.48).min(b.w - 28.).clamp(48., 116.);
    let av = Box2::new(b.x + (b.w - avatar_s) * 0.5, b.y + 16., avatar_s, avatar_s);
    if let Some(img) = images.get_cover(img_key, avatar_s, avatar_s) {
        let _ = g.preview(av, img.w, img.h, &img.bgra);
    } else {
        g.dot(av.x + av.w * 0.5, av.y + av.h * 0.5, av.w * 0.5, 0x1c2536);
        let init: String = member
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect();
        g.text(av, &init, 18.0, true, ACCENT, 0.5);
    }
    let max_c = ((b.w - 14.) / 6.8).floor().clamp(8., 22.) as usize;
    g.text(
        Box2::new(b.x + 8., b.y + avatar_s + 26., b.w - 16., 20.),
        &truncate(&member.name, max_c),
        12.5,
        true,
        INK,
        0.5,
    );
    g.text(
        Box2::new(b.x + 8., b.y + avatar_s + 46., b.w - 16., 18.),
        &truncate(&member.character, max_c),
        11.0,
        false,
        INK_MUTED,
        0.5,
    );
}

pub fn draw_episode_card(
    g: &Graphics,
    b: Box2,
    ep: &EpisodeInfo,
    img_key: &str,
    images: &ImageStore,
    hovered: bool,
    watched: bool,
) {
    g.panel(
        b,
        12.,
        Some(if hovered { BG_SURFACE_HOVER } else { BG_SURFACE }),
        None,
        0.,
    );
    if hovered {
        g.panel(b, 12., None, Some(ACCENT), 1.6);
    } else {
        draw_etched_rim(g, b, 12.);
    }

    // 16:9 episode still thumbnail on the left
    let th = (b.h - 16.).max(48.);
    let tw = (th * (16.0 / 9.0)).min(b.w * 0.42);
    let thumb = Box2::new(b.x + 8., b.y + 8., tw, th);
    if let Some(img) = images.get_cover(img_key, thumb.w, thumb.h) {
        let _ = g.preview(thumb, img.w, img.h, &img.bgra);
    } else {
        g.panel(thumb, 8., Some(BG_DARK), Some(BORDER_SOFT), 1.0);
        g.text(
            thumb,
            &format!("E{:02}", ep.episode_number),
            13.0,
            true,
            INK_MUTED,
            0.5,
        );
    }

    // Episode play overlay on hover over thumbnail
    if hovered {
        let pill = Box2::new(
            thumb.x + (thumb.w - 34.) * 0.5,
            thumb.y + (thumb.h - 34.) * 0.5,
            34.,
            34.,
        );
        g.panel(pill, 17., Some(ACCENT), None, 0.);
        g.text(pill, "▶", 13.0, true, ACCENT_INK, 0.5);
    }

    let tx = thumb.x + thumb.w + 12.;
    let mw = (b.x + b.w - tx - 12.).max(60.);

    // Top row: E01 pill + rating + runtime
    let ep_pill = Box2::new(tx, b.y + 10., 36., 20.);
    g.panel(ep_pill, 5., Some(BG_ACTIVE), Some(ACCENT), 1.0);
    g.text(
        ep_pill,
        &format!("E{:02}", ep.episode_number),
        10.0,
        true,
        ACCENT,
        0.5,
    );

    let mut mx = ep_pill.x + ep_pill.w + 8.;
    if ep.vote_average > 0.0 {
        let rtxt = format!("★ {:.1}", ep.vote_average);
        g.text(Box2::new(mx, b.y + 10., 48., 20.), &rtxt, 11.0, true, GOLD, 0.0);
        mx += 48.;
    }
    if let Some(min) = ep.runtime {
        g.text(
            Box2::new(mx, b.y + 10., 46., 20.),
            &format!("{min}m"),
            11.0,
            false,
            INK_MUTED,
            0.0,
        );
    }
    if watched {
        let wp = Box2::new(b.x + b.w - 30., b.y + 10., 20., 20.);
        g.panel(wp, 10., Some(ACCENT), None, 0.);
        g.text(wp, "✓", 10.5, true, ACCENT_INK, 0.5);
    }

    // Episode title
    let title = if ep.name.trim().is_empty() {
        format!("Episode {}", ep.episode_number)
    } else {
        ep.name.clone()
    };
    let max_t = ((mw / 7.0).floor().clamp(10., 42.)) as usize;
    g.text(
        Box2::new(tx, b.y + 34., mw, 21.),
        &truncate(&title, max_t),
        13.0,
        true,
        INK,
        0.0,
    );

    // 2-line overview snippet
    if !ep.overview.trim().is_empty() {
        let lines = wrap_lines(g, &ep.overview, 11.0, false, mw, 2);
        let mut ly = b.y + 56.;
        for line in lines {
            g.text(
                Box2::new(tx, ly, mw, 16.),
                &line,
                11.0,
                false,
                INK_MUTED,
                0.0,
            );
            ly += 15.;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollbarGeom {
    pub track: Box2,
    pub thumb: Box2,
    pub max_scroll: f32,
    pub travel: f32,
}

/// Shared pixel-exact geometry for the hover-reveal right-edge scrollbar.
pub fn scrollbar_geom(view_w: f32, view_h: f32, page_h: f32, scroll_y: f32) -> Option<ScrollbarGeom> {
    let max_scroll = (page_h - view_h).max(0.);
    if max_scroll <= 1.0 || view_h < 60. {
        return None;
    }
    let track_x = (view_w - 13.).max(0.);
    let track_y = 8.;
    let track_h = (view_h - 16.).max(20.);
    let track = Box2::new(track_x, track_y, 9., track_h);
    let ratio = (view_h / page_h).clamp(0.05, 1.0);
    let thumb_h = (track_h * ratio).clamp(40., track_h);
    let travel = (track_h - thumb_h).max(0.);
    let t = (scroll_y / max_scroll).clamp(0., 1.);
    let thumb = Box2::new(track_x, track_y + travel * t, 9., thumb_h);
    Some(ScrollbarGeom {
        track,
        thumb,
        max_scroll,
        travel,
    })
}

pub fn draw_provider_card(
    g: &Graphics,
    b: Box2,
    p: &EmbedProvider,
    active: bool,
    hovered: bool,
    ping_status: Option<&Result<u128, String>>,
) {
    let fill = if active {
        0x10271d
    } else if hovered {
        BG_SURFACE_HOVER
    } else {
        BG_SURFACE
    };
    g.panel(b, 12., Some(fill), None, 0.);
    if active {
        g.panel(b, 12., None, Some(ACCENT), 1.8);
    } else if hovered {
        g.panel(b, 12., None, Some(0x3f5475), 1.2);
    } else {
        draw_etched_rim(g, b, 12.);
    }

    // Provider name + domain tag
    let (nw, _) = g.measure(p.name, 14.5, true);
    g.text(
        Box2::new(b.x + 14., b.y + 12., nw + 6., 22.),
        p.name,
        14.5,
        true,
        INK,
        0.0,
    );
    if p.is_default {
        let dpill = Box2::new(b.x + 14. + nw + 12., b.y + 14., 58., 18.);
        g.panel(dpill, 4., Some(0x192334), Some(BORDER), 1.0);
        g.text(dpill, "DEFAULT", 8.8, true, CYAN, 0.5);
    }

    // Status pill top-right
    if active {
        let ap = Box2::new(b.x + b.w - 78., b.y + 12., 64., 22.);
        g.panel(ap, 11., Some(ACCENT), None, 0.);
        g.text(ap, "✓ Active", 10.5, true, ACCENT_INK, 0.5);
    } else if let Some(status) = ping_status {
        let (lbl, bg, fg, stroke) = match status {
            Ok(ms) => (format!("{ms}ms"), 0x103322, ACCENT, ACCENT),
            Err(_) => ("Offline".to_string(), 0x2c1419, 0xf87171, 0x7f1d1d),
        };
        let sp = Box2::new(b.x + b.w - 68., b.y + 13., 54., 20.);
        g.panel(sp, 10., Some(bg), Some(stroke), 1.0);
        g.text(sp, &lbl, 9.8, true, fg, 0.5);
    } else {
        g.text(
            Box2::new(b.x + b.w - 134., b.y + 13., 120., 20.),
            p.domain,
            10.8,
            false,
            INK_MUTED,
            1.0,
        );
    }

    // Description wrapped neatly
    let lines = wrap_lines(g, p.description, 11.5, false, (b.w - 28.).max(80.), 2);
    let mut ly = b.y + 42.;
    for line in lines {
        g.text(
            Box2::new(b.x + 14., ly, b.w - 28., 18.),
            &line,
            11.5,
            false,
            if active { 0xb5e5cc } else { INK_MUTED },
            0.0,
        );
        ly += 16.;
    }
}

pub fn draw_person_hero(
    g: &Graphics,
    b: Box2,
    person: Option<&PersonDetail>,
    img_key: Option<&str>,
    images: &ImageStore,
) {
    let Some(p) = person else {
        g.text(b, "Loading actor profile…", 15.0, true, INK_SOFT, 0.5);
        return;
    };
    let av_s = (b.h - 24.).clamp(96., 168.);
    let av = Box2::new(b.x, b.y + (b.h - av_s) * 0.5, av_s, av_s);
    if let Some(k) = img_key
        && let Some(img) = images.get_cover(k, av.w, av.h)
    {
        let _ = g.preview(av, img.w, img.h, &img.bgra);
    } else {
        g.dot(av.x + av.w * 0.5, av.y + av.h * 0.5, av.w * 0.5, 0x1c2536);
        let init: String = p
            .name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect();
        g.text(av, &init, 32.0, true, ACCENT, 0.5);
    }
    let tx = av.x + av.w + 26.;
    let mw = (b.x + b.w - tx - 10.).max(180.);
    g.text(Box2::new(tx, b.y + 12., mw, 36.), &p.name, 28.0, true, INK, 0.0);

    let mut meta = Vec::new();
    if !p.known_for_department.is_empty() {
        meta.push(p.known_for_department.clone());
    }
    if !p.birthday.is_empty() {
        meta.push(format!("Born {}", p.birthday));
    }
    if !p.place_of_birth.is_empty() {
        meta.push(p.place_of_birth.clone());
    }
    if !meta.is_empty() {
        g.text(
            Box2::new(tx, b.y + 52., mw, 22.),
            &truncate(&meta.join("  ·  "), 96),
            12.5,
            true,
            ACCENT,
            0.0,
        );
    }
    let bio = if p.biography.trim().is_empty() {
        "No biography available for this actor.".into()
    } else {
        p.biography.clone()
    };
    let lines = wrap_lines(g, &bio, 13.0, false, mw, 5);
    let mut ly = b.y + 82.;
    for line in lines {
        g.text(Box2::new(tx, ly, mw, 20.), &line, 13.0, false, INK_SOFT, 0.0);
        ly += 20.;
    }
}

pub fn draw_toast(g: &Graphics, view_w: f32, view_h: f32, text: &str) {
    let (tw, _) = g.measure(text, 12.5, true);
    let w = (tw + 38.).clamp(160., (view_w - 60.).max(160.));
    let h = 38.;
    let box2 = Box2::new((view_w - w) * 0.5, view_h - h - 22., w, h);
    g.panel(box2, 19., Some(0x10281e), Some(ACCENT), 1.4);
    g.text(box2, text, 12.5, true, INK, 0.5);
}

pub fn draw_scrollbar(g: &Graphics, geom: ScrollbarGeom, thumb_hot: bool, dragging: bool) {
    // Sleek smoked track capsule
    g.panel(geom.track, 4.5, Some(0x111722), Some(0x28354c), 1.0);
    // Thumb pill (brighter when hovered, emerald when actively dragging)
    let (fill, border) = if dragging {
        (ACCENT, Some(0x86efac))
    } else if thumb_hot {
        (0x3a4d6b, Some(ACCENT))
    } else {
        (0x4b5f7d, Some(0x647a9c))
    };
    g.panel(geom.thumb, 4.5, Some(fill), border, 1.0);
}

#[derive(Clone, Copy, Debug)]
pub struct SetupModalGeom {
    pub card: Box2,
    pub close: Box2,
    pub rat_input: Box2,
    pub rat_show: Box2,
    pub rat_paste: Box2,
    pub api_input: Box2,
    pub api_show: Box2,
    pub api_paste: Box2,
    pub save: Box2,
    pub settings: Box2,
    pub skip: Box2,
}

/// Viewport-centered geometry for the fresh-start TMDB key setup modal.
pub fn setup_modal_geom(view_w: f32, view_h: f32) -> SetupModalGeom {
    let w = (view_w - 48.).clamp(340., 560.);
    let h = 408.;
    let x = ((view_w - w) * 0.5).max(12.);
    let y = ((view_h - h) * 0.5).max(12.);
    let card = Box2::new(x, y, w, h);
    let pad = 26.;
    let inner_w = w - pad * 2.;
    let close = Box2::new(x + w - pad - 30., y + 20., 30., 30.);

    let btn_show_w = 64.;
    let btn_paste_w = 70.;
    let gap = 8.;
    let input_w = (inner_w - btn_show_w - btn_paste_w - gap * 2.).max(140.);
    let ih = 38.;

    let rat_y = y + 148.;
    let rat_input = Box2::new(x + pad, rat_y, input_w, ih);
    let rat_show = Box2::new(rat_input.x + rat_input.w + gap, rat_y, btn_show_w, ih);
    let rat_paste = Box2::new(rat_show.x + rat_show.w + gap, rat_y, btn_paste_w, ih);

    let api_y = y + 226.;
    let api_input = Box2::new(x + pad, api_y, input_w, ih);
    let api_show = Box2::new(api_input.x + api_input.w + gap, api_y, btn_show_w, ih);
    let api_paste = Box2::new(api_show.x + api_show.w + gap, api_y, btn_paste_w, ih);

    let by = y + h - pad - 40.;
    let save = Box2::new(x + pad, by, 160., 40.);
    let settings = Box2::new(save.x + save.w + 10., by, 144., 40.);
    let skip = Box2::new(x + w - pad - 104., by, 104., 40.);

    SetupModalGeom {
        card,
        close,
        rat_input,
        rat_show,
        rat_paste,
        api_input,
        api_show,
        api_paste,
        save,
        settings,
        skip,
    }
}

/// Measure cumulative DirectWrite prefix widths for a string at 13px Segoe UI.
pub fn measure_char_xs(g: &Graphics, text: &str, size: f32) -> Vec<f32> {
    let mut xs = Vec::with_capacity(text.chars().count() + 1);
    xs.push(0.);
    let mut prefix = String::with_capacity(text.len());
    for ch in text.chars() {
        prefix.push(ch);
        let (w, _) = g.measure(&prefix, size, false);
        xs.push(w);
    }
    xs
}

/// Compute horizontal scroll offset so the active cursor stays inside `avail_w`.
pub fn compute_input_scroll(xs: &[f32], cursor: usize, avail_w: f32, prev_scroll: f32) -> f32 {
    if xs.is_empty() || avail_w <= 10. {
        return 0.;
    }
    let total_w = *xs.last().unwrap_or(&0.);
    if total_w <= avail_w {
        return 0.;
    }
    let cx = xs[cursor.min(xs.len() - 1)];
    let mut scroll = prev_scroll.clamp(0., (total_w - avail_w).max(0.));
    if cx < scroll + 8. {
        scroll = (cx - 16.).max(0.);
    } else if cx > scroll + avail_w - 8. {
        scroll = (cx - avail_w + 16.).max(0.);
    }
    scroll.clamp(0., (total_w - avail_w).max(0.))
}

/// Slice a display string to the visible horizontal range `[scroll_x, scroll_x + avail_w]`.
pub fn visible_text_window(
    text: &str,
    xs: &[f32],
    scroll_x: f32,
    avail_w: f32,
) -> (usize, usize, f32) {
    let n = xs.len().saturating_sub(1);
    if n == 0 {
        return (0, 0, 0.);
    }
    let mut start = 0;
    while start < n && xs[start + 1] <= scroll_x + 0.5 {
        start += 1;
    }
    let mut end = start;
    while end < n && xs[end + 1] - scroll_x <= avail_w + 2. {
        end += 1;
    }
    let _ = text;
    (start, end, xs[start] - scroll_x)
}

#[allow(clippy::too_many_arguments)]
/// Draw a custom rounded text input field with selection highlight, horizontal scrolling,
/// placeholder text, clear `×` button, and blinking caret.
/// Returns `(char_xs, scroll_x)` for exact click/drag hit-testing.
pub fn draw_text_input(
    g: &Graphics,
    b: Box2,
    display_text: &str,
    placeholder: &str,
    radius: f32,
    sel_range: Option<(usize, usize)>,
    cursor: usize,
    focused: bool,
    hovered: bool,
    caret_on: bool,
    prev_scroll_x: f32,
) -> (Vec<f32>, f32) {
    let fill = if focused { 0x0a111d } else { 0x0d1320 };
    let border = if focused {
        ACCENT
    } else if hovered {
        0x3f5373
    } else {
        0x28354d
    };
    g.panel(b, radius, Some(fill), Some(border), if focused { 1.4 } else { 1.0 });

    let pad_l = 12.;
    let pad_r = if !display_text.is_empty() { 28. } else { 12. };
    let text_x = b.x + pad_l;
    let avail_w = (b.w - pad_l - pad_r).max(16.);
    let xs = measure_char_xs(g, display_text, 13.0);
    let scroll_x = compute_input_scroll(&xs, cursor, avail_w, prev_scroll_x);

    if display_text.is_empty() {
        let pb = Box2::new(text_x, b.y, avail_w, b.h);
        g.text(pb, placeholder, 12.5, false, 0x5c6e89, 0.0);
    } else {
        let (vis_a, vis_b, lead_dx) = visible_text_window(display_text, &xs, scroll_x, avail_w);
        let draw_x = text_x + lead_dx;
        if let Some((sa, sb)) = sel_range {
            let ca = sa.clamp(vis_a, vis_b);
            let cb = sb.clamp(vis_a, vis_b);
            if cb > ca {
                let x0 = (text_x + xs[ca] - scroll_x).max(text_x);
                let x1 = (text_x + xs[cb] - scroll_x).min(text_x + avail_w);
                if x1 > x0 + 0.5 {
                    let sy = b.y + (b.h - 20.) * 0.5;
                    g.panel(
                        Box2::new(x0, sy, x1 - x0, 20.),
                        3.0,
                        Some(0x164e36),
                        Some(ACCENT),
                        0.8,
                    );
                }
            }
        }
        let s_byte = crate::win_helpers::char_to_byte(display_text, vis_a);
        let e_byte = crate::win_helpers::char_to_byte(display_text, vis_b);
        let slice = &display_text[s_byte..e_byte];
        let tb = Box2::new(draw_x, b.y, (text_x + avail_w + 4. - draw_x).max(0.), b.h);
        g.text(tb, slice, 13.0, false, INK, 0.0);

        let clear_box = Box2::new(b.x + b.w - 26., b.y + (b.h - 22.) * 0.5, 22., 22.);
        g.text(clear_box, "×", 14.0, true, 0x94a3b8, 0.5);
    }

    if focused && sel_range.is_none() && caret_on {
        let cur_idx = cursor.min(xs.len().saturating_sub(1));
        let cx = (text_x + xs[cur_idx] - scroll_x).clamp(text_x, text_x + avail_w);
        let cy = b.y + (b.h - 17.) * 0.5;
        g.rect(Box2::new(cx, cy, 1.8, 17.), 0.9, ACCENT, None);
    }

    (xs, scroll_x)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_setup_modal(
    g: &Graphics,
    view_w: f32,
    view_h: f32,
    geom: SetupModalGeom,
    rat_display: &str,
    rat_sel: Option<(usize, usize)>,
    rat_cursor: usize,
    rat_focused: bool,
    rat_revealed: bool,
    rat_prev_scroll: f32,
    api_display: &str,
    api_sel: Option<(usize, usize)>,
    api_cursor: usize,
    api_focused: bool,
    api_revealed: bool,
    api_prev_scroll: f32,
    hovered: Option<&str>,
    caret_on: bool,
) -> ((Vec<f32>, f32), (Vec<f32>, f32)) {
    // True premultiplied semi-transparent scrim tiled cleanly across the viewport.
    let tile = view_h.max(1.);
    let mut tx = 0.;
    while tx < view_w {
        let _ = g.preview(Box2::new(tx, 0., tile, tile), 1, 1, &[12, 7, 4, 212]);
        tx += tile;
    }

    let c = geom.card;
    g.panel(c, 18., Some(0x101725), Some(0x2d3e5a), 1.4);
    draw_etched_rim(g, c, 18.);

    // Emerald icon badge + title
    let pad = 26.;
    let badge = Box2::new(c.x + pad, c.y + 22., 34., 34.);
    g.panel(badge, 10., Some(BG_ACTIVE), Some(ACCENT), 1.0);
    g.text(badge, "▶", 13.0, true, ACCENT, 0.5);

    g.text(
        Box2::new(badge.x + badge.w + 12., c.y + 20., c.w - 130., 28.),
        "Welcome to Sprig Movies",
        21.0,
        true,
        INK,
        0.0,
    );
    g.text(
        Box2::new(badge.x + badge.w + 12., c.y + 46., c.w - 130., 18.),
        "TMDB Setup  ·  Keys are stored locally only",
        11.5,
        true,
        ACCENT,
        0.0,
    );

    // Close button (×)
    let close_hov = hovered == Some("modal_close");
    draw_button(
        g,
        geom.close,
        "×",
        8.,
        if close_hov { BG_SURFACE_HOVER } else { BG_DARK },
        Some(if close_hov { ACCENT } else { BORDER }),
        if close_hov { INK } else { INK_SOFT },
        16.0,
    );

    // Subtitle (wrapped cleanly inside the modal card)
    let sub_lines = wrap_lines(
        g,
        "Enter or paste your TMDB Read Access Token or API Key below to load movies, series, cast, and trailers. No keys are bundled with this app.",
        12.5,
        false,
        c.w - pad * 2.,
        2,
    );
    let mut sy = c.y + 78.;
    for line in sub_lines {
        g.text(Box2::new(c.x + pad, sy, c.w - pad * 2., 18.), &line, 12.5, false, INK_SOFT, 0.0);
        sy += 19.;
    }

    // Field 1: Read Access Token
    g.text(
        Box2::new(c.x + pad, geom.rat_input.y - 20., c.w - pad * 2., 16.),
        "READ ACCESS TOKEN (BEARER)",
        10.5,
        true,
        ACCENT,
        0.0,
    );
    let rat_out = draw_text_input(
        g,
        geom.rat_input,
        rat_display,
        "eyJhbGciOiJIUzI1NiJ9...",
        9.,
        rat_sel,
        rat_cursor,
        rat_focused,
        hovered == Some("modal_rat_input"),
        caret_on,
        rat_prev_scroll,
    );
    draw_button(
        g,
        geom.rat_show,
        if rat_revealed { "Hide" } else { "Show" },
        9.,
        if hovered == Some("modal_rat_show") {
            BG_SURFACE_HOVER
        } else {
            BG_SURFACE
        },
        Some(BORDER),
        INK_SOFT,
        11.5,
    );
    draw_button(
        g,
        geom.rat_paste,
        "Paste",
        9.,
        if hovered == Some("modal_rat_paste") {
            BG_SURFACE_HOVER
        } else {
            BG_SURFACE
        },
        Some(BORDER),
        INK,
        12.5,
    );

    // Field 2: API Key (v3)
    g.text(
        Box2::new(c.x + pad, geom.api_input.y - 20., c.w - pad * 2., 16.),
        "API KEY (V3)",
        10.5,
        true,
        ACCENT,
        0.0,
    );
    let api_out = draw_text_input(
        g,
        geom.api_input,
        api_display,
        "32-character TMDB v3 API key...",
        9.,
        api_sel,
        api_cursor,
        api_focused,
        hovered == Some("modal_api_input"),
        caret_on,
        api_prev_scroll,
    );
    draw_button(
        g,
        geom.api_show,
        if api_revealed { "Hide" } else { "Show" },
        9.,
        if hovered == Some("modal_api_show") {
            BG_SURFACE_HOVER
        } else {
            BG_SURFACE
        },
        Some(BORDER),
        INK_SOFT,
        11.5,
    );
    draw_button(
        g,
        geom.api_paste,
        "Paste",
        9.,
        if hovered == Some("modal_api_paste") {
            BG_SURFACE_HOVER
        } else {
            BG_SURFACE
        },
        Some(BORDER),
        INK,
        12.5,
    );

    // Helper note
    g.text(
        Box2::new(c.x + pad, geom.api_input.y + geom.api_input.h + 18., c.w - pad * 2., 18.),
        "Either one works. Free keys: themoviedb.org/settings/api  ·  Press Tab to switch fields.",
        11.5,
        false,
        INK_MUTED,
        0.0,
    );

    // Footer buttons
    draw_button(
        g,
        geom.save,
        "Save & Continue",
        10.,
        if hovered == Some("modal_save") {
            ACCENT_HOVER
        } else {
            ACCENT
        },
        None,
        ACCENT_INK,
        13.0,
    );
    draw_button(
        g,
        geom.settings,
        "Open Settings  →",
        10.,
        if hovered == Some("modal_settings") {
            BG_SURFACE_HOVER
        } else {
            BG_SURFACE
        },
        Some(BORDER),
        INK,
        12.5,
    );
    draw_button(
        g,
        geom.skip,
        "Skip for now",
        10.,
        if hovered == Some("modal_skip") {
            BG_SURFACE_HOVER
        } else {
            BG_DARK
        },
        Some(BORDER_SOFT),
        INK_SOFT,
        12.5,
    );

    (rat_out, api_out)
}

fn short_count(n: u32) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f32 / 1000.)
    } else {
        n.to_string()
    }
}
