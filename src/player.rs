use crate::config::app_data_dir;
use sprig_native::graphics::Box2;
use std::{
    cell::RefCell,
    fs,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use webview2_com::{
    ContainsFullScreenElementChangedEventHandler,
    CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
        COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_3,
        ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Environment,
    },
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, WebResourceRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowPlacement,
                HWND_TOP, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
                SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongW, SetWindowPlacement, SetWindowPos,
                WINDOWPLACEMENT, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU,
                WS_THICKFRAME,
            },
        },
    },
    core::{BOOL, HSTRING, Interface, PWSTR},
};

const PLAYER_HOST: &str = "player.sprigmovies.local";

/// Allowlist for TOP-LEVEL navigations only (prevents click-jacking top frame to ad/scam sites).
const ALLOWED_TOP_DOMAINS: &[&str] = &[
    PLAYER_HOST,
    "vidsrc.sh",
    "vidsrc.to",
    "vidsrc.cc",
    "vidsrc.me",
    "vidsrc.xyz",
    "vidsrc.net",
    "vidsrc.pm",
    "vidsrc.in",
    "vidsrc.stream",
    "vidsrc.vip",
    "cloudnestra.com",
    "videasy.org",
    "videasy.net",
    "vidlink.pro",
    "embed.su",
    "2embed.cc",
    "2embed.skin",
    "youtube.com",
    "youtube-nocookie.com",
];

/// Curated network-level blocklist of streaming ad networks, popunder scripts, click trackers,
/// push notification spam, and crypto miners. Never touches video segments (.m3u8/.ts/.mp4).
const AD_HOST_SUBSTRINGS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "googletagmanager.com",
    "google-analytics.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "propellerclick.com",
    "adsterra.com",
    "exoclick.com",
    "exdynsrv.com",
    "realsrv.com",
    "magsrv.com",
    "tsyndicate.com",
    "juicyads.com",
    "trafficjunky.net",
    "trafficjunky.com",
    "trafficstars.com",
    "hilltopads.net",
    "hilltopads.com",
    "clickadu.com",
    "admaven.com",
    "ad-maven.com",
    "monetag.com",
    "onclkds.com",
    "a-ads.com",
    "adcash.com",
    "bidvertiser.com",
    "zeropark.com",
    "plugrush.com",
    "galaksion.com",
    "evadav.com",
    "richads.com",
    "notix.io",
    "onesignal.com",
    "pushwoosh.com",
    "outbrain.com",
    "taboola.com",
    "mgid.com",
    "revcontent.com",
    "pubmatic.com",
    "rubiconproject.com",
    "criteo.com",
    "criteo.net",
    "adnxs.com",
    "openx.net",
    "smartadserver.com",
    "yieldmo.com",
    "indexww.com",
    "casalemedia.com",
    "amazon-adsystem.com",
    "histats.com",
    "whos.amung.us",
    "mc.yandex.ru",
    "statcounter.com",
    "highperformanceformat.com",
    "profitabledisplaynetwork.com",
    "profitablegatecpm.com",
    "effectivegatecpm.com",
    "topcreativeformat.com",
    "highcpmgate.com",
    "highcpmrevenuegate.com",
    "al5sm.com",
    "izcle.com",
    "ueuop.com",
    "nap5k.com",
    "onclickalgo.com",
    "onclickmax.com",
    "onclickperformance.com",
    "onclickmega.com",
    "acscdn.com",
    "adsco.re",
    "adskeeper.com",
    "adserver",
    "adsystem",
    "popunder",
    "syndication.realsrv",
    "coinhive.com",
    "crypto-loot.com",
    "jsecoin.com",
    "dolohen.com",
    "pemsrv.com",
    "tsyndicate",
    "tsynd",
    "adtrue.com",
    "vdo.ai",
    "connatix.com",
    "aniview.com",
    "primis.tech",
    "360yield.com",
    "scorecardresearch.com",
    "moatads.com",
    "quantserve.com",
    "adsrvr.org",
    "advertising.com",
    "adform.net",
    "sharethrough.com",
    "triplelift.com",
    "teads.tv",
    "lkqd.net",
    "springserve.com",
    "spotxchange.com",
    "vidible.tv",
    "clck.yandex",
    "s7.addthis.com",
    "bidgear.com",
    "adspyglass.com",
    "exosrv.com",
    "betteradsystem.com",
    "juicyads",
    "dtscout.com",
    "tsynd",
    "go.stripchat",
    "go.chaturbate",
    "bongacams",
    "livejasmin",
    "1xbet",
    "bet365",
    "melbet",
    "mostbet",
    "stake.com",
    "roobet",
];

const AD_PATH_PATTERNS: &[&str] = &[
    "/popunder",
    "/pop.js",
    "/pops.js",
    "/popads",
    "/ads.js",
    "/ad.js",
    "/adscript",
    "/adsbygoogle",
    "/pagead/",
    "/prebid",
    "/vast.xml",
    "/vpaid",
    "/banner_ad",
    "/clicktrack",
    "/redirect.php?",
];

const YT_WRAPPER_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="referrer" content="strict-origin-when-cross-origin">
<style>
  html, body {
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    background: #05070c;
    overflow: hidden;
  }
  iframe {
    width: 100%;
    height: 100%;
    border: 0;
    display: block;
    background: #05070c;
  }
</style>
</head>
<body>
<iframe id="yt" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share; fullscreen" referrerpolicy="strict-origin-when-cross-origin" allowfullscreen></iframe>
<script>
  const key = new URLSearchParams(location.search).get("v") || "";
  if (/^[A-Za-z0-9_-]{6,20}$/.test(key)) {
    document.getElementById("yt").src = "https://www.youtube.com/embed/" + key + "?autoplay=1&rel=0&modestbranding=1&playsinline=1";
  }
</script>
</body>
</html>
"#;

/// Early-injected shield script executing inside every frame before page scripts run.
/// Blocks window.open popups, off-origin _blank/_top redirects, transparent click-jack overlays,
/// and hides common ad banner containers without touching the video player or controls.
const SHIELD_JS: &str = r#"(() => {
  if (window.__sprigShieldInstalled) return;
  window.__sprigShieldInstalled = true;

  // 1. Neutralize window.open popup spawning when popup blocking is active.
  const noopOpen = (...args) => (window.__sprigBlockPopups !== false ? null : origOpen.apply(window, args));
  const origOpen = window.open;
  try { Object.defineProperty(window, 'open', { value: noopOpen, writable: false, configurable: false }); }
  catch (_) { window.open = noopOpen; }

  // 2. Neutralize beforeunload traps.
  try { Object.defineProperty(window, 'onbeforeunload', { get: () => null, set: () => {}, configurable: false }); }
  catch (_) {}

  // 3. Block popup/off-origin anchor hijacks & remove invisible click-jacking overlays.
  const isSuspiciousOverlay = (el) => {
    if (window.__sprigBlockPopups === false) return false;
    if (!el || el === document.body || el === document.documentElement) return false;
    const tag = el.tagName;
    if (tag === 'VIDEO' || tag === 'IFRAME' || tag === 'BUTTON' || tag === 'INPUT' || tag === 'SELECT') return false;
    const cs = getComputedStyle(el);
    if (cs.position !== 'fixed' && cs.position !== 'absolute') return false;
    const z = parseInt(cs.zIndex, 10);
    if (!Number.isFinite(z) || z < 999) return false;
    const r = el.getBoundingClientRect();
    if (r.width < window.innerWidth * 0.65 || r.height < window.innerHeight * 0.65) return false;
    const op = parseFloat(cs.opacity);
    const bg = cs.backgroundColor || '';
    const transparent = op <= 0.08 || bg === 'transparent' || bg === 'rgba(0, 0, 0, 0)';
    const hasVideo = !!el.querySelector('video, iframe');
    return transparent && !hasVideo;
  };

  const cleanupOverlays = () => {
    try {
      const nodes = document.querySelectorAll('div, a, section, aside');
      for (let i = 0; i < nodes.length; i++) {
        if (isSuspiciousOverlay(nodes[i])) {
          nodes[i].style.pointerEvents = 'none';
          nodes[i].style.display = 'none';
        }
      }
    } catch (_) {}
  };

  document.addEventListener('click', (e) => {
    if (window.__sprigBlockPopups === false) return;
    try {
      const path = e.composedPath ? e.composedPath() : [e.target];
      for (const el of path) {
        if (el && el.tagName === 'A') {
          const target = (el.getAttribute('target') || '').toLowerCase();
          const href = el.getAttribute('href') || '';
          if (target === '_blank' || target === '_top' || target === '_parent') {
            e.preventDefault();
            e.stopImmediatePropagation();
            return false;
          }
          if (/^https?:\/\//i.test(href)) {
            const u = new URL(href);
            if (u.hostname !== location.hostname) {
              e.preventDefault();
              e.stopImmediatePropagation();
              return false;
            }
          }
        }
        if (isSuspiciousOverlay(el)) {
          el.style.pointerEvents = 'none';
          el.style.display = 'none';
          e.preventDefault();
          e.stopImmediatePropagation();
          return false;
        }
      }
    } catch (_) {}
  }, true);

  // 4. Lightweight cosmetic ad hiding (never touches video/iframe/controls).
  const injectCss = () => {
    const existing = document.getElementById('__sprig_ad_css');
    if (window.__sprigBlockAds === false) {
      if (existing) existing.remove();
      return;
    }
    if (existing) return;
    const style = document.createElement('style');
    style.id = '__sprig_ad_css';
    style.textContent = `
      ins.adsbygoogle,
      [class*="popunder"],
      [id*="popunder"],
      [class*="ad-banner"],
      [id^="google_ads_"],
      [id^="taboola-"],
      [id^="outbrain-"],
      .exo_wrapper,
      .mgbox { display: none !important; visibility: hidden !important; pointer-events: none !important; }
    `;
    (document.head || document.documentElement).appendChild(style);
  };

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => { injectCss(); cleanupOverlays(); });
  } else {
    injectCss();
    cleanupOverlays();
  }
  setInterval(cleanupOverlays, 1200);
})();"#;

fn extract_host(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host_port = rest.split(['/', '?', '#']).next()?;
    let host = host_port.split('@').next_back()?.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn is_allowed_top_navigation(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower == "about:blank" || lower.starts_with("blob:") || lower.starts_with("data:") {
        return true;
    }
    let Some(host) = extract_host(&lower) else {
        // Block non-http(s) hijacks like intent://, tg://, mailto:, ms-windows-store://
        return false;
    };
    ALLOWED_TOP_DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

pub fn is_ad_or_tracker_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(host) = extract_host(&lower) else {
        return false;
    };
    // Never block YouTube video streams or our local player host.
    if host == PLAYER_HOST
        || host.ends_with(".googlevideo.com")
        || host.ends_with(".ytimg.com")
        || host == "youtube.com"
        || host.ends_with(".youtube.com")
        || host.ends_with(".youtube-nocookie.com")
    {
        return false;
    }
    // Never block obvious media segment / subtitle files.
    let path_only = lower.split('?').next().unwrap_or(&lower);
    if path_only.ends_with(".m3u8")
        || path_only.ends_with(".ts")
        || path_only.ends_with(".mp4")
        || path_only.ends_with(".m4s")
        || path_only.ends_with(".webm")
        || path_only.ends_with(".vtt")
        || path_only.ends_with(".srt")
    {
        return false;
    }
    if AD_HOST_SUBSTRINGS.iter().any(|p| host.contains(p)) {
        return true;
    }
    AD_PATH_PATTERNS.iter().any(|p| lower.contains(p))
}

#[derive(Clone)]
pub struct ShieldState {
    pub block_popups: Arc<AtomicBool>,
    pub block_ads: Arc<AtomicBool>,
    pub blocked_count: Arc<AtomicU64>,
}

impl ShieldState {
    pub fn new(block_popups: bool, block_ads: bool) -> Self {
        Self {
            block_popups: Arc::new(AtomicBool::new(block_popups)),
            block_ads: Arc::new(AtomicBool::new(block_ads)),
            blocked_count: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn update(&self, block_popups: bool, block_ads: bool) {
        self.block_popups.store(block_popups, Ordering::Relaxed);
        self.block_ads.store(block_ads, Ordering::Relaxed);
    }

    pub fn reset_count(&self) {
        self.blocked_count.store(0, Ordering::Relaxed);
    }

    pub fn count(&self) -> u64 {
        self.blocked_count.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy)]
struct SavedWindow {
    style: i32,
    ex_style: i32,
    placement: WINDOWPLACEMENT,
}

fn enter_true_fullscreen(hwnd: HWND, saved: &mut Option<SavedWindow>) -> Option<RECT> {
    unsafe {
        if saved.is_none() {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut placement).is_ok() {
                *saved = Some(SavedWindow {
                    style,
                    ex_style,
                    placement,
                });
            }
        }
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut mi).as_bool() {
            return None;
        }
        let cur_style = saved
            .map(|s| s.style)
            .unwrap_or_else(|| GetWindowLongW(hwnd, GWL_STYLE));
        let strip = (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_SYSMENU.0) as i32;
        SetWindowLongW(hwnd, GWL_STYLE, cur_style & !strip);
        let mon_w = mi.rcMonitor.right - mi.rcMonitor.left;
        let mon_h = mi.rcMonitor.bottom - mi.rcMonitor.top;
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            mi.rcMonitor.left,
            mi.rcMonitor.top,
            mon_w,
            mon_h,
            SWP_NOOWNERZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        Some(RECT {
            left: 0,
            top: 0,
            right: mon_w,
            bottom: mon_h,
        })
    }
}

fn exit_true_fullscreen(hwnd: HWND, saved: &mut Option<SavedWindow>) {
    let Some(prev) = saved.take() else {
        return;
    };
    unsafe {
        SetWindowLongW(hwnd, GWL_STYLE, prev.style);
        SetWindowLongW(hwnd, GWL_EXSTYLE, prev.ex_style);
        let _ = SetWindowPlacement(hwnd, &prev.placement);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
    }
}

#[derive(Default)]
struct Inner {
    initializing: bool,
    visible: bool,
    fullscreen: bool,
    saved_window: Option<SavedWindow>,
    error: Option<String>,
    pending_url: Option<String>,
    pending_rect: Option<Box2>,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
}

/// Embedded Microsoft Edge WebView2 player hosted directly inside Sprig Movies' Win32 HWND.
/// Includes a 5-layer ad, popup, click-jack, and redirect shield.
pub struct EmbeddedPlayer {
    inner: Rc<RefCell<Inner>>,
    shield: ShieldState,
    hwnd: Option<HWND>,
    web_dir: PathBuf,
}

impl EmbeddedPlayer {
    pub fn new(block_popups: bool, block_ads: bool) -> Self {
        let web_dir = app_data_dir().join("player_host");
        let _ = fs::create_dir_all(&web_dir);
        let _ = fs::write(web_dir.join("yt.html"), YT_WRAPPER_HTML);
        Self {
            inner: Rc::new(RefCell::new(Inner::default())),
            shield: ShieldState::new(block_popups, block_ads),
            hwnd: None,
            web_dir,
        }
    }

    pub fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = Some(hwnd);
    }

    /// Reclaim Win32 keyboard focus from the embedded WebView2 child window
    /// so typing in the native top search input works while the player is open.
    pub fn focus_host_window(&self) {
        if let Some(hwnd) = self.hwnd {
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
        }
    }

    pub fn set_shield(&self, block_popups: bool, block_ads: bool) {
        self.shield.update(block_popups, block_ads);
        if let Some(wv) = self.inner.borrow().webview.as_ref() {
            let js = HSTRING::from(format!(
                "window.__sprigBlockPopups={block_popups};window.__sprigBlockAds={block_ads};"
            ));
            unsafe {
                let _ = wv.ExecuteScript(&js, None);
            }
        }
    }

    pub fn blocked_count(&self) -> u64 {
        self.shield.count()
    }

    pub fn error(&self) -> Option<String> {
        self.inner.borrow().error.clone()
    }

    pub fn is_ready(&self) -> bool {
        self.inner.borrow().webview.is_some()
    }

    pub fn trailer_url(key: &str) -> String {
        format!("https://{PLAYER_HOST}/yt.html?v={key}")
    }

    pub fn show_url(&mut self, url: String, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.show_url_inner(url, wake, false);
    }

    /// Navigate to the next/previous episode or alternate server while preserving borderless
    /// monitor fullscreen if the user is already watching in fullscreen.
    pub fn show_url_keeping_fullscreen(
        &mut self,
        url: String,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        self.show_url_inner(url, wake, true);
    }

    fn show_url_inner(
        &mut self,
        url: String,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
        keep_fullscreen: bool,
    ) {
        self.shield.reset_count();
        {
            let mut st = self.inner.borrow_mut();
            st.visible = true;
            if !keep_fullscreen {
                st.fullscreen = false;
                if let Some(hwnd) = self.hwnd {
                    exit_true_fullscreen(hwnd, &mut st.saved_window);
                }
            }
            st.error = None;
            st.pending_url = Some(url.clone());
            if let (Some(ctrl), Some(wv)) = (st.controller.as_ref(), st.webview.as_ref()) {
                let target = HSTRING::from(url.as_str());
                unsafe {
                    let _ = wv.Navigate(&target);
                    let _ = ctrl.SetIsVisible(true);
                }
                drop(st);
                self.apply_bounds();
                return;
            }
            if st.initializing {
                return;
            }
            st.initializing = true;
        }
        self.init_webview(wake);
    }

    pub fn hide(&mut self) {
        let mut st = self.inner.borrow_mut();
        st.visible = false;
        st.fullscreen = false;
        if let Some(hwnd) = self.hwnd {
            exit_true_fullscreen(hwnd, &mut st.saved_window);
        }
        st.pending_url = None;
        if let Some(ctrl) = st.controller.as_ref() {
            unsafe {
                let _ = ctrl.SetIsVisible(false);
            }
        }
        if let Some(wv) = st.webview.as_ref() {
            let blank = HSTRING::from("about:blank");
            unsafe {
                let _ = wv.Navigate(&blank);
            }
        }
    }

    pub fn sync_bounds(&mut self, logical_rect: Box2) {
        {
            let mut st = self.inner.borrow_mut();
            st.pending_rect = Some(logical_rect);
            if !st.visible {
                return;
            }
        }
        self.apply_bounds();
    }

    fn apply_bounds(&self) {
        let Some(hwnd) = self.hwnd else { return };
        let st = self.inner.borrow();
        let Some(ctrl) = st.controller.as_ref() else {
            return;
        };
        if !st.visible {
            return;
        }
        unsafe {
            let rect = if st.fullscreen {
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                r
            } else if let Some(b) = st.pending_rect {
                let dpi = GetDpiForWindow(hwnd).max(96) as f32;
                let s = dpi / 96.0;
                RECT {
                    left: (b.x * s).round() as i32,
                    top: (b.y * s).round() as i32,
                    right: ((b.x + b.w) * s).round() as i32,
                    bottom: ((b.y + b.h) * s).round() as i32,
                }
            } else {
                return;
            };
            let _ = ctrl.SetBounds(rect);
            let _ = ctrl.SetIsVisible(true);
        }
    }

    fn init_webview(&mut self, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
        let Some(hwnd) = self.hwnd else {
            self.inner.borrow_mut().error = Some("Window handle unavailable.".into());
            self.inner.borrow_mut().initializing = false;
            return;
        };
        let data_dir = app_data_dir().join("webview2_data");
        let _ = fs::create_dir_all(&data_dir);
        let data_dir_h = HSTRING::from(data_dir.to_string_lossy().as_ref());
        let web_dir = self.web_dir.clone();
        let inner = self.inner.clone();
        let shield = self.shield.clone();

        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |hr, env| {
                    if let Err(err) = hr {
                        inner.borrow_mut().initializing = false;
                        inner.borrow_mut().error = Some(format!("WebView2 init failed: {err}"));
                        if let Some(w) = &wake {
                            w();
                        }
                        return Ok(());
                    }
                    let Some(env): Option<ICoreWebView2Environment> = env else {
                        inner.borrow_mut().initializing = false;
                        inner.borrow_mut().error = Some("WebView2 environment missing.".into());
                        return Ok(());
                    };
                    let inner2 = inner.clone();
                    let web_dir2 = web_dir.clone();
                    let wake2 = wake.clone();
                    let shield2 = shield.clone();
                    let env_for_req = env.clone();
                    let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(
                        Box::new(move |chr, ctrl| {
                            let mut st = inner2.borrow_mut();
                            st.initializing = false;
                            if let Err(err) = chr {
                                st.error = Some(format!("WebView2 controller failed: {err}"));
                                if let Some(w) = &wake2 {
                                    w();
                                }
                                return Ok(());
                            }
                            let Some(ctrl): Option<ICoreWebView2Controller> = ctrl else {
                                st.error = Some("WebView2 controller missing.".into());
                                return Ok(());
                            };

                            if let Ok(ctrl2) = ctrl.cast::<ICoreWebView2Controller2>() {
                                let _ = ctrl2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                                    A: 255,
                                    R: 5,
                                    G: 7,
                                    B: 12,
                                });
                            }

                            let Ok(wv) = ctrl.CoreWebView2() else {
                                st.error = Some("CoreWebView2 interface unavailable.".into());
                                return Ok(());
                            };

                            // Virtual host for YouTube trailers with proper https origin & Referer.
                            if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                                let host = HSTRING::from(PLAYER_HOST);
                                let folder = HSTRING::from(web_dir2.to_string_lossy().as_ref());
                                let _ = wv3.SetVirtualHostNameToFolderMapping(
                                    &host,
                                    &folder,
                                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
                                );
                            }

                            // LAYER 1: Block all popup windows / window.open tabs.
                            let mut nw_token = 0i64;
                            let nw_shield = shield2.clone();
                            let nw_wake = wake2.clone();
                            let nw_handler = NewWindowRequestedEventHandler::create(Box::new(
                                move |_, args| {
                                    if nw_shield.block_popups.load(Ordering::Relaxed)
                                        && let Some(args) = args
                                    {
                                        let _ = args.SetHandled(true);
                                        nw_shield.blocked_count.fetch_add(1, Ordering::Relaxed);
                                        if let Some(w) = &nw_wake {
                                            w();
                                        }
                                    }
                                    Ok(())
                                },
                            ));
                            let _ = wv.add_NewWindowRequested(&nw_handler, &mut nw_token);

                            // LAYER 2A: Strict top-level navigation guard (blocks click-bait redirects).
                            let mut nav_token = 0i64;
                            let nav_shield = shield2.clone();
                            let nav_wake = wake2.clone();
                            let nav_handler = NavigationStartingEventHandler::create(Box::new(
                                move |_, args| {
                                    if nav_shield.block_popups.load(Ordering::Relaxed)
                                        && let Some(args) = args
                                    {
                                        let mut uri = PWSTR::null();
                                        if args.Uri(&mut uri).is_ok() && !uri.is_null() {
                                            let url = uri.to_string().unwrap_or_default();
                                            windows::Win32::System::Com::CoTaskMemFree(Some(
                                                uri.0.cast(),
                                            ));
                                            if !is_allowed_top_navigation(&url) {
                                                let _ = args.SetCancel(true);
                                                nav_shield
                                                    .blocked_count
                                                    .fetch_add(1, Ordering::Relaxed);
                                                if let Some(w) = &nav_wake {
                                                    w();
                                                }
                                            }
                                        }
                                    }
                                    Ok(())
                                },
                            ));
                            let _ = wv.add_NavigationStarting(&nav_handler, &mut nav_token);

                            // LAYER 2B: Sub-frame ad & redirect blocker.
                            let mut fnav_token = 0i64;
                            let fnav_shield = shield2.clone();
                            let fnav_wake = wake2.clone();
                            let fnav_handler = NavigationStartingEventHandler::create(
                                Box::new(move |_, args| {
                                    if (fnav_shield.block_ads.load(Ordering::Relaxed)
                                        || fnav_shield.block_popups.load(Ordering::Relaxed))
                                        && let Some(args) = args
                                    {
                                        let mut uri = PWSTR::null();
                                        if args.Uri(&mut uri).is_ok() && !uri.is_null() {
                                            let url = uri.to_string().unwrap_or_default();
                                            windows::Win32::System::Com::CoTaskMemFree(Some(
                                                uri.0.cast(),
                                            ));
                                            if is_ad_or_tracker_url(&url) {
                                                let _ = args.SetCancel(true);
                                                fnav_shield
                                                    .blocked_count
                                                    .fetch_add(1, Ordering::Relaxed);
                                                if let Some(w) = &fnav_wake {
                                                    w();
                                                }
                                            }
                                        }
                                    }
                                    Ok(())
                                }),
                            );
                            let _ = wv.add_FrameNavigationStarting(&fnav_handler, &mut fnav_token);

                            // LAYER 3: Network-level ad & tracker interceptor (returns 204 Blocked).
                            let filter = HSTRING::from("*");
                            let _ = wv.AddWebResourceRequestedFilter(
                                &filter,
                                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                            );
                            let mut wr_token = 0i64;
                            let wr_shield = shield2.clone();
                            let wr_wake = wake2.clone();
                            let wr_handler = WebResourceRequestedEventHandler::create(Box::new(
                                move |_, args| {
                                    if !wr_shield.block_ads.load(Ordering::Relaxed) {
                                        return Ok(());
                                    }
                                    let Some(args) = args else {
                                        return Ok(());
                                    };
                                    let Ok(req) = args.Request() else {
                                        return Ok(());
                                    };
                                    let mut uri = PWSTR::null();
                                    if req.Uri(&mut uri).is_ok() && !uri.is_null() {
                                        let url = uri.to_string().unwrap_or_default();
                                        windows::Win32::System::Com::CoTaskMemFree(Some(
                                            uri.0.cast(),
                                        ));
                                        if is_ad_or_tracker_url(&url) {
                                            let reason = HSTRING::from("Blocked");
                                            let headers = HSTRING::from("");
                                            if let Ok(resp) = env_for_req
                                                .CreateWebResourceResponse(
                                                    None,
                                                    204,
                                                    &reason,
                                                    &headers,
                                                )
                                            {
                                                let _ = args.SetResponse(&resp);
                                                let prev = wr_shield
                                                    .blocked_count
                                                    .fetch_add(1, Ordering::Relaxed);
                                                // Wake sparsely so badge updates cleanly without spamming paints.
                                                if prev < 10 || prev % 5 == 0 {
                                                    if let Some(w) = &wr_wake {
                                                        w();
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    Ok(())
                                },
                            ));
                            let _ = wv.add_WebResourceRequested(&wr_handler, &mut wr_token);

                            // LAYER 4: Early-injected anti-popup, anti-overlay & cosmetic ad script.
                            let init_flags = HSTRING::from(format!(
                                "window.__sprigBlockPopups={};window.__sprigBlockAds={};",
                                shield2.block_popups.load(Ordering::Relaxed),
                                shield2.block_ads.load(Ordering::Relaxed)
                            ));
                            let _ = wv.AddScriptToExecuteOnDocumentCreated(&init_flags, None);
                            let js = HSTRING::from(SHIELD_JS);
                            let _ = wv.AddScriptToExecuteOnDocumentCreated(&js, None);

                            // LAYER 5: Deny spammy permission requests (notifications, location, etc.).
                            let mut perm_token = 0i64;
                            let perm_handler = PermissionRequestedEventHandler::create(Box::new(
                                move |_, args| {
                                    if let Some(args) = args {
                                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                                    }
                                    Ok(())
                                },
                            ));
                            let _ = wv.add_PermissionRequested(&perm_handler, &mut perm_token);

                            // True borderless monitor fullscreen (hides title bar AND Windows taskbar!).
                            let mut fs_token = 0i64;
                            let inner_fs = inner2.clone();
                            let ctrl_fs = ctrl.clone();
                            let fs_handler =
                                ContainsFullScreenElementChangedEventHandler::create(Box::new(
                                    move |sender, _| {
                                        if let Some(wv) = sender {
                                            let mut is_fs = BOOL(0);
                                            let _ = wv.ContainsFullScreenElement(&mut is_fs);
                                            let fs = is_fs.as_bool();
                                            let mut s = inner_fs.borrow_mut();
                                            s.fullscreen = fs;
                                            let rect = if fs {
                                                let mon_rect = enter_true_fullscreen(
                                                    hwnd,
                                                    &mut s.saved_window,
                                                );
                                                mon_rect.unwrap_or_else(|| {
                                                    let mut r = RECT::default();
                                                    let _ = GetClientRect(hwnd, &mut r);
                                                    r
                                                })
                                            } else {
                                                exit_true_fullscreen(hwnd, &mut s.saved_window);
                                                if let Some(b) = s.pending_rect {
                                                    let dpi = GetDpiForWindow(hwnd).max(96) as f32;
                                                    let sc = dpi / 96.0;
                                                    RECT {
                                                        left: (b.x * sc).round() as i32,
                                                        top: (b.y * sc).round() as i32,
                                                        right: ((b.x + b.w) * sc).round() as i32,
                                                        bottom: ((b.y + b.h) * sc).round() as i32,
                                                    }
                                                } else {
                                                    let mut r = RECT::default();
                                                    let _ = GetClientRect(hwnd, &mut r);
                                                    r
                                                }
                                            };
                                            if s.visible {
                                                let _ = ctrl_fs.SetBounds(rect);
                                            }
                                        }
                                        Ok(())
                                    },
                                ));
                            let _ = wv.add_ContainsFullScreenElementChanged(
                                &fs_handler,
                                &mut fs_token,
                            );

                            let rect = if let Some(b) = st.pending_rect {
                                let dpi = GetDpiForWindow(hwnd).max(96) as f32;
                                let sc = dpi / 96.0;
                                RECT {
                                    left: (b.x * sc).round() as i32,
                                    top: (b.y * sc).round() as i32,
                                    right: ((b.x + b.w) * sc).round() as i32,
                                    bottom: ((b.y + b.h) * sc).round() as i32,
                                }
                            } else {
                                let mut r = RECT::default();
                                let _ = GetClientRect(hwnd, &mut r);
                                r
                            };
                            let _ = ctrl.SetBounds(rect);

                            if st.visible {
                                if let Some(url) = st.pending_url.as_deref() {
                                    let target = HSTRING::from(url);
                                    let _ = wv.Navigate(&target);
                                }
                                let _ = ctrl.SetIsVisible(true);
                            } else {
                                let _ = ctrl.SetIsVisible(false);
                            }

                            st.controller = Some(ctrl);
                            st.webview = Some(wv);
                            drop(st);
                            if let Some(w) = &wake2 {
                                w();
                            }
                            Ok(())
                        }),
                    );
                    let _ = env.CreateCoreWebView2Controller(hwnd, &ctrl_handler);
                    Ok(())
                },
            ));
            let res =
                CreateCoreWebView2EnvironmentWithOptions(None, &data_dir_h, None, &env_handler);
            if let Err(err) = res {
                let mut st = self.inner.borrow_mut();
                st.initializing = false;
                st.error = Some(format!("WebView2 unavailable: {err}"));
            }
        }
    }
}

impl Drop for EmbeddedPlayer {
    fn drop(&mut self) {
        let mut st = self.inner.borrow_mut();
        st.visible = false;
        st.fullscreen = false;
        if let Some(hwnd) = self.hwnd {
            exit_true_fullscreen(hwnd, &mut st.saved_window);
        }
        st.pending_url = None;
        if let Some(ctrl) = st.controller.take() {
            unsafe {
                let _ = ctrl.Close();
            }
        }
        st.webview = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shield_blocks_ads_and_redirects_but_allows_video() {
        // Top-level navigation guard
        assert!(is_allowed_top_navigation("https://vidsrc.sh/embed/movie/550"));
        assert!(is_allowed_top_navigation("https://vidsrc.to/embed/tv/1396/1/1"));
        assert!(is_allowed_top_navigation("https://player.sprigmovies.local/yt.html?v=abc"));
        assert!(is_allowed_top_navigation("about:blank"));
        assert!(!is_allowed_top_navigation("https://scam-betting-redirect.com/offer"));
        assert!(!is_allowed_top_navigation("https://popads.net/go/123"));
        assert!(!is_allowed_top_navigation("intent://open-app"));

        // Network-level ad blocker
        assert!(is_ad_or_tracker_url("https://cdn.popads.net/pop.js"));
        assert!(is_ad_or_tracker_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js"));
        assert!(is_ad_or_tracker_url("https://s.magsrv.com/ad-provider.js"));
        assert!(is_ad_or_tracker_url("https://example.com/assets/popunder.js"));
        // Must NEVER block video streams or YouTube!
        assert!(!is_ad_or_tracker_url("https://cdn.example.com/hls/1080/index.m3u8"));
        assert!(!is_ad_or_tracker_url("https://cdn.example.com/hls/seg-001.ts"));
        assert!(!is_ad_or_tracker_url("https://r1---sn.googlevideo.com/videoplayback?id=1"));
        assert!(!is_ad_or_tracker_url("https://www.youtube.com/embed/dQw4w9WgXcQ"));
    }
}
