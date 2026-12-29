//! Work done away from the interface: files, network, pictures. Each job sends its result back.
use smooth_core::agents::Agent;
use smooth_core::color::Color;
use smooth_core::config::Config;
use smooth_core::date::{self, Date};
use smooth_core::feeds::{self, Town, Weather};
use smooth_core::i18n::tr;
use smooth_core::ics::{self, Event};
use smooth_core::removal::Remove;
use smooth_core::stash::is_shot;
use smooth_core::usage::{self, Plan};
use smooth_platform as os;
use smooth_platform::image::Pixels;
use smooth_platform::util::{data_dir, hwnd, thread, to_local};
use smooth_platform::Post;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Which of several answers to the same question counts. A slow one may arrive after a newer one, or after what it is
/// about was removed from the settings. Each answer carries the number of its question.
pub struct Turn(AtomicU64);
impl Turn {
    /// Another question: answers to the ones before no longer count.
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, SeqCst) + 1
    }
    pub fn counts(&self, turn: u64) -> bool {
        self.0.load(SeqCst) == turn
    }
}
pub static WEATHER: Turn = Turn(AtomicU64::new(0));
pub static TOWNS: Turn = Turn(AtomicU64::new(0));
pub static CALENDARS: Turn = Turn(AtomicU64::new(0));
pub static GITHUB: Turn = Turn(AtomicU64::new(0));

/// Everything that arrives from other threads. A number in front is the turn it belongs to.
pub enum Msg {
    Key(os::keys::Key),
    Track(Option<os::media::Track>),
    Players(Vec<os::media::Player>),
    Levels([f32; os::audio::BANDS]),
    Sound(os::audio::Sound),
    Net(os::net::Net),
    Screens(Vec<os::power::Screen>),
    Schemes((Option<os::power::Mode>, Vec<os::power::Plan>)),
    InUse(os::privacy::InUse),
    /// Windows is in Xbox mode, or no longer.
    Xbox(bool),
    Notes(os::notify::Event),
    Tray(os::tray::Event),
    Windows(os::wins::Change),
    Stats(os::stats::Stats, Option<Vec<os::stats::Process>>),
    Copied(ShotPayload, Pixels),
    NativeClipsChanged,
    NativeClips(u64, os::clipboard_history::Snapshot),
    /// The pointer moves with something dragged out of the stash.
    Dragged,
    /// It has been let go; `true` when somebody took it.
    Taken(bool),
    ShotSaved(Result<(u64, String), String>),
    PictureReady(u64, Result<PictureTarget, String>),
    PictureEditFailed(String),
    /// A file that could not be written.
    NotSaved(PathBuf),
    Icon(String, Option<Pixels>),
    /// The id and the name of an app that is gone, or what went wrong.
    Uninstalled(String, String, Result<(), String>),
    Apps(Vec<os::apps::App>),
    /// Installed apps changed on this computer.
    AppsChanged,
    /// Something was written in our own folder, by us or by somebody else.
    DataChanged,
    /// What is pinned to the Windows taskbar.
    Pins(Vec<smooth_core::tasks::Shortcut>),
    Name(String, String),
    Recent(Vec<(String, String)>),
    Files(String, Vec<os::files::Hit>),
    Weather(u64, Option<Weather>),
    Towns(u64, Vec<Town>),
    Events(u64, Vec<Event>),
    Github(u64, Vec<(Date, u8, u32)>),
    Limits(Vec<Plan>, Found),
    Release(crate::update::Answer),
    /// How much of the new version is here, 0–1.
    Fetched(f32),
    /// It is in place, or what went wrong.
    Updated(Result<(), String>),
    /// The threads of T3 Code, if they could be read.
    Agents(Option<Vec<Agent>>),
    /// The desktop picture of every screen, the accent colour of the main one, and blurred pictures for the glass.
    Wallpaper(Vec<(isize, Pixels)>, Option<Color>, Vec<(isize, Pixels)>),
    /// The wallpaper may have changed.
    DesktopChanged,
    Wallpapers(Vec<String>),
    ChosenIcon(String, String),
    /// The settings are in the file the user chose, or what went wrong.
    Kept(Result<(), String>),
    /// Settings from such a file; `None` if there are none in it.
    Loaded(Option<Box<Config>>),
    /// Colour under the pointer while picking; `true` when it was clicked.
    Picked(Option<(Color, i32, i32, bool)>),
}

/// A way back to the interface's thread, which it wakes up.
#[derive(Clone)]
pub struct Link {
    tx: Sender<Msg>,
    host: isize,
    woken: Arc<AtomicBool>,
}
impl Link {
    pub fn new(host: isize) -> (Link, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Link { tx, host, woken: Default::default() }, rx)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        // One wake-up is enough for any number of messages.
        if !self.woken.swap(true, SeqCst) {
            unsafe {
                let _ = PostMessageW(Some(hwnd(self.host)), crate::win::WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// Call before reading the messages.
    pub fn awake(&self) {
        self.woken.store(false, SeqCst);
    }
    pub fn post<T: 'static>(&self, wrap: fn(T) -> Msg) -> Post<T> {
        let me = Mutex::new(self.clone());
        Arc::new(move |v| me.lock().unwrap().send(wrap(v)))
    }
}

/// Loads pictures. Windows takes some 35 ms for one icon of a store app, hence several threads.
pub struct Loader(Sender<(String, Option<isize>)>);
impl Loader {
    pub fn new(link: &Link) -> Loader {
        let (tx, rx) = channel::<(String, Option<isize>)>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let (rx, link) = (rx.clone(), link.clone());
            thread("pictures", move || loop {
                let Ok((key, window)) = rx.lock().unwrap().recv() else { return };
                let p = crate::icons::load(&key, window);
                link.send(Msg::Icon(key, p));
            });
        }
        Loader(tx)
    }
    pub fn load(&self, key: String, window: Option<isize>) {
        let _ = self.0.send((key, window));
    }
}

/// Screenshot material held only in memory until the user asks to save.
#[derive(Clone)]
pub struct ShotPayload {
    pub pixels: Arc<Pixels>,
    pub png: Option<Arc<[u8]>>,
    pub name: String,
    pub original: Option<String>,
    pub id: u64,
}

impl ShotPayload {
    pub fn file(&self) -> Option<&str> {
        self.original.as_deref().filter(|p| Path::new(p).is_file())
    }
    /// Windows may finish its own save just after the clipboard event.
    pub fn preferred_file(&self) -> Option<String> {
        self.file().map(str::to_owned).or_else(|| os::apps::screenshots_dir().and_then(|dir| matching_original(&dir, &self.pixels)))
    }
}

/// The clipboard listener only previews newly taken screenshots. Windows owns history.
pub fn clips(link: &Link) -> Sender<()> {
    let (tx, rx) = channel();
    let link = link.clone();
    thread("screenshot preview", move || {
        let (reader, mut sequence) = (os::clipboard::reader(), 0);
        while rx.recv().is_ok() {
            // Wait for the screenshot tool to finish filling the clipboard.
            std::thread::sleep(Duration::from_millis(20));
            while rx.try_recv().is_ok() {}
            if os::clipboard::owner() == link.host || !is_shot(&os::clipboard::owner_program().unwrap_or_default(), os::keys::since_snip()) {
                continue;
            }
            let Some((pixels, png)) = os::clipboard::read_changed(reader, &mut sequence, true).and_then(|c| match c {
                os::clipboard::Clip::Image(p) => Some((p, None)),
                os::clipboard::Clip::Png(b) => Some((os::image::decode(&b, 0).ok()?, Some(b))),
                _ => None,
            }) else {
                continue;
            };
            let (shot, preview) = copied_screenshot(pixels, png);
            link.send(Msg::Copied(shot, preview));
        }
    });
    tx
}

fn copied_screenshot(p: Pixels, png: Option<Vec<u8>>) -> (ShotPayload, Pixels) {
    let k = (BIG as f32 / p.w.max(p.h).max(1) as f32).min(1.0);
    let preview = p.shrink(((p.w as f32 * k) as u32).max(1), ((p.h as f32 * k) as u32).max(1));
    let original = os::apps::screenshots_dir().and_then(|dir| matching_original(&dir, &p));
    let name = format!("{} {}.png", tr("Screenshot"), date::stamp(os::util::local_now()));
    let id = picture_id(&p) | (1 << 63);
    (ShotPayload { pixels: Arc::new(p), png: png.map(Arc::from), name, original, id }, preview)
}

/// An original is reusable only if its decoded pixels agree, not just its name or time.
fn matching_original(dir: &Path, picture: &Pixels) -> Option<String> {
    matching_screenshot(dir, picture, 8, Some(Duration::from_secs(30)))
}

fn matching_screenshot(dir: &Path, picture: &Pixels, limit: usize, age_limit: Option<Duration>) -> Option<String> {
    let now = std::time::SystemTime::now();
    let mut recent: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
                return None;
            }
            let m = entry.metadata().ok()?;
            let age = now.duration_since(m.modified().ok()?).unwrap_or_default();
            (m.is_file() && m.len() <= 96_000_000 && age_limit.is_none_or(|limit| age <= limit)).then_some((age, path))
        })
        .collect();
    recent.sort_unstable();
    recent.into_iter().take(limit).find_map(|(_, path)| {
        let p = path.to_str()?;
        (os::image::load_at_size(p, picture.w, picture.h).as_ref() == Some(picture)).then(|| p.to_owned())
    })
}

fn picture_id(p: &Pixels) -> u64 {
    p.bgra.as_chunks::<8>().0.iter().fold(p.w as u64 * 31 + p.h as u64, |h, c| (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(0x517c_c1b7_2722_0a95))
}

/// The longer side of a picture that is looked at closely.
pub const BIG: u32 = 720;

/// A file is written only after the user accepts the Save As dialog.
pub fn save_shot(link: &Link, shot: ShotPayload) {
    let link = link.clone();
    thread("save screenshot", move || {
        if let Some(path) = shot.preferred_file() {
            os::util::reveal(&path);
            link.send(Msg::ShotSaved(Ok((shot.id, path))));
            return;
        }
        let Some(path) = crate::pick::screenshot(&shot.name) else { return };
        let path = Path::new(&path);
        let result = (|| {
            let bytes = match shot.png {
                Some(ref b) => b.clone(),
                None => Arc::from(os::image::encode_png(&shot.pixels).map_err(|e| e.to_string())?),
            };
            smooth_core::store::write_atomic(path, &bytes).map_err(|e| e.to_string())
        })();
        link.send(Msg::ShotSaved(result.map(|_| (shot.id, path.to_string_lossy().into_owned()))));
    });
}

pub enum EditPicture {
    Shot(ShotPayload),
    History(windows::ApplicationModel::DataTransfer::ClipboardHistoryItem),
}

#[derive(Clone)]
pub struct PictureData {
    pub pixels: Arc<Pixels>,
    png: Option<Arc<[u8]>>,
    name: String,
    shot_id: Option<u64>,
}

impl From<ShotPayload> for PictureData {
    fn from(shot: ShotPayload) -> Self {
        Self { pixels: shot.pixels, png: shot.png, name: shot.name, shot_id: Some(shot.id) }
    }
}

pub enum PictureTarget {
    Original { path: String, shot_id: Option<u64> },
    Memory { picture: PictureData, preview: Pixels },
}

fn picture_target(picture: PictureData, original: Option<String>, cached: impl FnOnce(&Pixels) -> Option<String>) -> PictureTarget {
    if let Some(path) = original {
        return PictureTarget::Original { path, shot_id: picture.shot_id };
    }
    if let Some(path) = cached(&picture.pixels) {
        // Opening a file owned by Snipping Tool is not the same as saving it. Keep Save available.
        return PictureTarget::Original { path, shot_id: None };
    }
    let p = &picture.pixels;
    let bound = p.w.max(p.h).max(1);
    let scaled = |n| ((u64::from(n) * 1800 / u64::from(bound)).max(1)) as u32;
    let preview = if bound <= 1800 { (**p).clone() } else { p.shrink(scaled(p.w), scaled(p.h)) };
    PictureTarget::Memory { picture, preview }
}

pub fn resolve_picture(link: &Link, source: EditPicture) -> u64 {
    static REQUEST: AtomicU64 = AtomicU64::new(0);
    let request = REQUEST.fetch_add(1, SeqCst);
    let link = link.clone();
    thread("find picture", move || {
        let result = (|| {
            let (picture, original) = match source {
                EditPicture::Shot(shot) => {
                    let original = shot.file().filter(|p| os::image::load_at_size(p, shot.pixels.w, shot.pixels.h).as_ref() == Some(shot.pixels.as_ref())).map(str::to_owned);
                    (shot.into(), original)
                }
                EditPicture::History(item) => {
                    let pixels = os::clipboard_history::Item::picture(&item).ok_or_else(|| tr("It is no longer there").to_owned())?;
                    let name = format!("{} {}.png", tr("Picture"), date::stamp(os::util::local_now()));
                    (PictureData { pixels: Arc::new(pixels), png: None, name, shot_id: None }, None)
                }
            };
            // Only a click requests this broader search; it never adds files to clipboard history.
            let original = original.or_else(|| os::apps::screenshots_dir().and_then(|dir| matching_screenshot(&dir, &picture.pixels, 32, None)));
            Ok(picture_target(picture, original, |pixels| os::apps::snipping_cache_dir().and_then(|dir| matching_screenshot(&dir, pixels, 32, None))))
        })();
        link.send(Msg::PictureReady(request, result));
    });
    request
}

pub fn open_in_snipping(link: &Link, path: String) {
    let link = link.clone();
    thread("open picture in Snipping Tool", move || launch_snipping(&link, &path));
}

fn launch_snipping(link: &Link, path: &str) {
    if !os::apps::snipping_edit(path) {
        link.send(Msg::PictureEditFailed(tr("Snipping Tool could not open this picture.").into()));
    }
}

/// Only the separate Save a copy and edit action can get here.
fn save_picture(ask: impl FnOnce() -> Option<String>, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<Option<String>, String> {
    let Some(path) = ask() else { return Ok(None) };
    write(Path::new(&path))?;
    Ok(Some(path))
}

pub fn save_for_snipping(link: &Link, picture: PictureData) {
    static SAVING: AtomicBool = AtomicBool::new(false);
    if SAVING.swap(true, SeqCst) {
        return;
    }
    let link = link.clone();
    thread("save picture for Snipping Tool", move || {
        let result = save_picture(
            || crate::pick::picture_for_snipping(&picture.name),
            |path| {
                let bytes = match picture.png {
                    Some(bytes) => bytes,
                    None => Arc::from(os::image::encode_png(&picture.pixels).map_err(|e| e.to_string())?),
                };
                smooth_core::store::write_atomic(path, &bytes).map_err(|e| e.to_string())
            },
        );
        match result {
            Ok(Some(path)) => {
                if let Some(id) = picture.shot_id {
                    link.send(Msg::ShotSaved(Ok((id, path.clone()))));
                }
                launch_snipping(&link, &path);
            }
            Ok(None) => {}
            Err(e) => link.send(Msg::PictureEditFailed(e)),
        }
        SAVING.store(false, SeqCst);
    });
}

#[derive(Clone, Copy)]
pub struct StatsAsk {
    pub disks: bool,
    pub disk_activity: bool,
    pub top: Option<bool>,
}

/// Measures the computer when asked: `Some(true)` also lists what takes the most memory, `Some(false)` processor.
pub fn stats(link: &Link) -> Sender<StatsAsk> {
    let (tx, rx) = channel::<StatsAsk>();
    let link = link.clone();
    thread("stats", move || {
        let mut s = os::stats::Sampler::default();
        while let Ok(mut ask) = rx.recv() {
            while let Ok(next) = rx.try_recv() {
                ask = next;
            }
            let now = s.sample(ask.disks, ask.disk_activity);
            let list = match ask.top {
                Some(m) => Some(s.top(6, m)),
                None => {
                    s.clear_top();
                    None
                }
            };
            link.send(Msg::Stats(now, list));
        }
    });
    tx
}

static APPS: AtomicU64 = AtomicU64::new(0);
pub fn apps(link: &Link) {
    let link = link.clone();
    let turn = APPS.fetch_add(1, SeqCst) + 1;
    thread("apps", move || {
        // Quick to read, so the bar does not wait for the list of apps to have its pins.
        link.send(Msg::Pins(os::apps::taskbar_pins()));
        let mut v = os::apps::installed();
        let games = os::apps::steam();
        fn key(a: &os::apps::App) -> (&str, &str) {
            (&a.id, &a.name)
        }
        let shortcuts = smooth_core::tasks::steam_shortcuts(v.iter().map(key), games.iter().map(key));
        for (g, shortcut) in games.into_iter().zip(shortcuts) {
            // Keep the Start shortcut and let the manifest supply the game folder.
            if let Some(i) = shortcut {
                let a = &mut v[i];
                if a.id == g.id && a.place.is_empty() {
                    a.place = g.place;
                }
            } else {
                v.push(g);
            }
        }
        v.sort_by_cached_key(|a| smooth_core::search::plain(&a.name));
        // A newer scan has started in the meantime.
        if APPS.load(SeqCst) == turn {
            link.send(Msg::Apps(v));
        }
    });
}
/// Remove an app, and tell when it is gone. An uninstaller asks questions and starts others to do the
/// work, so what counts is the list of Windows. After ten minutes nobody waits any more.
pub fn uninstall(link: &Link, a: os::apps::App) {
    let link = link.clone();
    thread("uninstall", move || {
        let there = || match &a.remove {
            Remove::Entry(e) => os::apps::listed(e),
            Remove::Steam(_) => os::apps::steam().iter().any(|g| g.id == a.id),
            _ => false,
        };
        let done = match os::apps::uninstall(&a.remove) {
            Ok(false) => return,
            Ok(true) => {
                let mut turns = 0;
                while there() {
                    turns += 1;
                    if turns > 300 {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                Ok(())
            }
            Err(e) => Err(e),
        };
        link.send(Msg::Uninstalled(a.id, a.name, done));
    });
}
pub fn describe(link: &Link, exe: String) {
    let link = link.clone();
    thread("name", move || {
        let name = os::wins::describe(&exe);
        link.send(Msg::Name(exe, name));
    });
}
pub fn recent(link: &Link) {
    let link = link.clone();
    thread("recent", move || link.send(Msg::Recent(os::apps::recent(6))));
}
pub fn wallpapers(link: &Link) {
    let link = link.clone();
    thread("wallpapers", move || link.send(Msg::Wallpapers(os::wallpaper::choices(60))));
}

static QUERY: AtomicU64 = AtomicU64::new(0);
pub fn files(link: &Link, query: String) {
    let link = link.clone();
    let turn = QUERY.fetch_add(1, SeqCst) + 1;
    thread("files", move || {
        const MAX: usize = 8;
        // Something else may be typed in the meantime.
        let current = || QUERY.load(SeqCst) == turn;
        let mut hits = os::files::search(&query, MAX).unwrap_or_default();
        if current() {
            link.send(Msg::Files(query.clone(), hits.clone()));
        }
        if hits.len() < MAX && current() {
            let more = os::files::elsewhere(&query, MAX - hits.len());
            if !more.is_empty() && current() {
                hits.extend(more);
                link.send(Msg::Files(query, hits));
            }
        }
    });
}

pub fn weather(link: &Link, t: &Town) {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=7",
        t.lat, t.lon
    );
    let (link, turn) = (link.clone(), WEATHER.next());
    thread("weather", move || link.send(Msg::Weather(turn, os::web::get(&url).ok().and_then(|j| feeds::weather(&j)))));
}
pub fn towns(link: &Link, name: &str) {
    // It knows `zh`, but not `zh-tw`.
    let lang = smooth_core::i18n::language_code().split('-').next().unwrap_or("en");
    let (link, turn, names, alias) = (link.clone(), TOWNS.next(), feeds::town_names(name), feeds::city_alias(name));
    thread("towns", move || {
        let ask = |name: &str| {
            let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=50&language={lang}&name={}", smooth_core::search::encode(name));
            os::web::get(&url).ok()
        };
        let towns = if let Some(alias) = alias {
            let name = &names[0];
            let answers = [ask(name), ask(&alias)];
            feeds::towns(answers.iter().flatten().map(String::as_str), name)
        } else {
            names
                .iter()
                .find_map(|name| {
                    let all = feeds::towns([ask(name)?.as_str()], name);
                    (!all.is_empty()).then_some(all)
                })
                .unwrap_or_default()
        };
        link.send(Msg::Towns(turn, towns));
    });
}
/// Calendars from last year to next year; a calendar that cannot be fetched keeps its last copy.
pub fn calendars(link: &Link, urls: Vec<String>) {
    // Many years of appointments can be longer than other documents.
    const LARGEST: usize = 32 << 20;
    let (link, turn) = (link.clone(), CALENDARS.next());
    thread("calendars", move || {
        let today = Date::of(os::util::local_now());
        let dir = data_dir().join("calendars");
        let _ = std::fs::create_dir_all(&dir);
        let mut all = vec![];
        for u in &urls {
            let copy = dir.join(format!("{:016x}.ics", hash(u)));
            let text = match os::web::get_up_to(u, LARGEST) {
                Ok(t) if ics::whole(&t) => {
                    let _ = smooth_core::store::write_atomic(&copy, t.as_bytes());
                    t
                }
                _ => std::fs::read_to_string(&copy).unwrap_or_default(),
            };
            all.extend(ics::events(&text, today.add(-60), today.add(370), &to_local));
        }
        all.sort_by_key(|e| e.start);
        link.send(Msg::Events(turn, all));
    });
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
pub fn github(link: &Link, user: &str) {
    if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return;
    }
    let url = format!("https://github.com/users/{user}/contributions");
    let (link, turn) = (link.clone(), GITHUB.next());
    thread("github", move || {
        if let Ok(t) = os::web::get(&url) {
            link.send(Msg::Github(turn, feeds::contributions(&t)));
        }
    });
}

/// Where the status line command leaves what Claude Code told it.
pub fn claude_file() -> PathBuf {
    data_dir().join("claude.json")
}
fn age(p: &Path) -> Option<i64> {
    Some(p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}
/// What the search for limits came upon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// A change to local sign-in state can mean a different account.
    pub codex_since: Option<i64>,
    /// Accounts T3 Code knows; `None` when it is not on this PC.
    pub t3: Option<usize>,
    /// The Claude app writes its limits down here.
    pub claude: bool,
    /// Accounts in each source of one's own.
    pub own: Vec<usize>,
}

pub fn agents(link: &Link) {
    let link = link.clone();
    thread("agents", move || {
        let rows = os::agents::root().and_then(|r| os::agents::read(&r));
        link.send(Msg::Agents(rows.map(|r| smooth_core::agents::agents(&r))));
    });
}
/// Reads the limits the tools left on this computer, and whatever else the settings name.
pub fn limits(link: &Link, cfg: &smooth_core::config::Ai) {
    let (link, cfg) = (link.clone(), cfg.clone());
    thread("limits", move || {
        let f = claude_file();
        let app = claude_app_file();
        let claude = app.is_some();
        let mut all = vec![];
        if cfg.claude {
            all.extend(os::util::read(&f).and_then(|t| usage::claude(&t, age(&f)?)));
            all.extend(app.and_then(claude_app));
        }
        let home = cfg.codex.then(codex_home).flatten();
        let codex_since = home.as_ref().and_then(|p| age(&p.join("auth.json")));
        if let Some(home) = &home {
            all.extend(codex(home.join("sessions"), codex_since));
        }
        let files = os::agents::limits(cfg.t3);
        let mut t3: Vec<Plan> = files.iter().flatten().filter_map(|t| usage::t3(t)).collect();
        // It reads all accounts together, so one that stayed behind was removed there.
        let newest = t3.iter().map(|p| p.seen).max().unwrap_or(0);
        t3.retain(|p| p.seen > newest - 86400);
        let mut found = Found { codex_since, t3: files.map(|_| t3.len()), claude, own: vec![] };
        if cfg.t3 {
            all.extend(t3);
        }
        for s in &cfg.sources {
            let own = match s.starts_with("https://") {
                true => usage::own(&fetched(s), s, os::util::now()),
                false => os::util::read(s).map(|t| usage::own(&t, s, age(s.as_ref()).unwrap_or(0))).unwrap_or_default(),
            };
            found.own.push(own.len());
            all.extend(own);
        }
        all = usage::merge(all);
        // Claude and Codex first, accounts of one service together.
        let maker: Vec<String> = all.iter().map(|p| p.maker.clone()).collect();
        all.sort_by_key(|p| match p.id.as_str() {
            "claude" => 0,
            "codex" => 1,
            _ => 2 + maker.iter().position(|m| *m == p.maker).unwrap_or(0),
        });
        // A slow custom source may have kept this worker alive across an account switch.
        if home.as_ref().and_then(|p| age(&p.join("auth.json"))) == codex_since {
            link.send(Msg::Limits(all, found));
        }
    });
}
/// A page that was asked for before.
struct Page {
    url: String,
    text: String,
    /// When it came. `None` while somebody is still waiting for it.
    at: Option<Instant>,
}
/// A page, asked for at most every five minutes.
fn fetched(url: &str) -> String {
    static KEPT: Mutex<Vec<Page>> = Mutex::new(vec![]);
    kept(&KEPT, url, || os::web::get(url).unwrap_or_default())
}
/// Nobody waits for a page that somebody else is fetching: a server may take very long, and the other limits have nothing to do with it.
fn kept(pages: &Mutex<Vec<Page>>, url: &str, get: impl FnOnce() -> String) -> String {
    {
        let mut pages = pages.lock().unwrap();
        match pages.iter_mut().find(|p| p.url == url) {
            Some(p) if p.at.is_none_or(|t| t.elapsed().as_secs() < 290) => return p.text.clone(),
            Some(p) => p.at = None,
            None => pages.push(Page { url: url.into(), text: String::new(), at: None }),
        }
    }
    let text = get();
    if let Some(p) = pages.lock().unwrap().iter_mut().find(|p| p.url == url) {
        (p.text, p.at) = (text.clone(), Some(Instant::now()));
    }
    text
}
type Dated = (std::time::SystemTime, PathBuf);
/// In the folder of the Claude app: there is one for each edition of it, including MSIX packages.
fn claude_app_file() -> Option<Dated> {
    let dir = |v: &str| std::env::var_os(v).map(PathBuf::from);
    claude_app_file_in(dir("LOCALAPPDATA").as_deref(), dir("APPDATA").as_deref())
}
fn claude_app_file_in(local: Option<&Path>, roaming: Option<&Path>) -> Option<Dated> {
    const NAME: &str = "plan-usage-history.json";
    let editions = local.into_iter().flat_map(|d| std::fs::read_dir(d.join("Claude-Data")).into_iter().flatten().flatten().map(|e| e.path()));
    let msix = local.into_iter().flat_map(|d| {
        std::fs::read_dir(d.join("Packages"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().starts_with("claude_"))
            .map(|e| e.path().join(r"LocalCache\Roaming\Claude"))
    });
    let files = editions.chain(msix).chain(roaming.map(|d| d.join("Claude"))).map(|d| d.join(NAME));
    files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f))).max_by_key(|f| f.0)
}
fn claude_app(f: Dated) -> Option<Plan> {
    // It is written a few times an hour and looked at more often.
    static KEPT: Mutex<Option<(Dated, String)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap();
    if kept.as_ref().is_none_or(|k| k.0 != f) {
        let text = os::util::read(&f.1)?;
        *kept = Some((f, text));
    }
    usage::claude_app(&kept.as_ref()?.1, os::util::now())
}
fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))
}
fn codex(root: PathBuf, since: Option<i64>) -> Option<Plan> {
    use std::io::{Read, Seek, SeekFrom};
    // Year, month, day: the newest folders are the last ones by name.
    let newest = |p: &PathBuf| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v.reverse();
        v
    };
    let days = newest(&root).into_iter().take(2).flat_map(|y| newest(&y).into_iter().take(2)).flat_map(|m| newest(&m).into_iter().take(4));
    let mut files: Vec<_> = days.take(6).flat_map(|d| newest(&d)).filter_map(|f| Some((age(&f)?, f))).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.truncate(12);
    // Nothing has to be read again while none of them has grown.
    type Seen = (Option<i64>, Vec<(PathBuf, u64)>);
    static KEPT: Mutex<Option<(Seen, Option<Plan>)>> = Mutex::new(None);
    let seen = (since, files.iter().map(|(_, f)| (f.clone(), f.metadata().map_or(0, |m| m.len()))).collect());
    let mut kept = KEPT.lock().unwrap();
    if let Some((_, plan)) = kept.as_ref().filter(|k| k.0 == seen) {
        return plan.clone();
    }
    let plan = usage::newest_codex(&files, since, |f| {
        // The limits are repeated all the time, so the end of the file is enough.
        let mut f = std::fs::File::open(f).ok()?;
        let len = f.metadata().ok()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(512 << 10))).ok()?;
        let mut b = vec![];
        f.take(512 << 10).read_to_end(&mut b).ok()?;
        Some(b)
    });
    *kept = Some((seen, plan.clone()));
    plan
}

static LOOK: AtomicU64 = AtomicU64::new(0);
/// The longer side of the small picture of a desktop.
const SMALL: f32 = 480.0;
/// `screens`: all with a bar, the main one first, as id, x, y, width, height. `blur`: whether the glass needs pictures too.
pub fn wallpaper(link: &Link, screens: Vec<(isize, i32, i32, i32, i32)>, blur: bool) {
    let link = link.clone();
    let turn = LOOK.fetch_add(1, SeqCst) + 1;
    thread("wallpaper", move || {
        let (mut small, mut accent, mut blurred) = (vec![], None, vec![]);
        for (id, x, y, w, h) in screens {
            let now = os::wallpaper::current(x + w / 2, y + h / 2);
            let k = SMALL / w.max(h).max(1) as f32;
            let p = os::wallpaper::pixels(&now, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
            if small.is_empty() {
                accent = smooth_core::color::accent(&p.rgba());
            }
            small.push((id, p));
            if blur {
                let mut p = os::wallpaper::pixels(&now, (w / 8).max(1) as u32, (h / 8).max(1) as u32);
                p.blur(9);
                blurred.push((id, p));
            }
        }
        // Drop the result if a newer check has started.
        if LOOK.load(SeqCst) == turn {
            link.send(Msg::Wallpaper(small, accent, blurred));
        }
    });
}

/// Let the user choose a picture for an app.
pub fn choose_icon(link: &Link, id: String) {
    let link = link.clone();
    thread("icon", move || {
        if let Some(p) = crate::pick::picture() {
            link.send(Msg::ChosenIcon(id, p));
        }
    });
}

/// Write the settings into a file the user chooses.
pub fn keep_settings(link: &Link, cfg: Config) {
    let link = link.clone();
    thread("settings", move || {
        if let Some(p) = crate::pick::settings(true) {
            link.send(Msg::Kept(cfg.save(Path::new(&p)).map_err(|e| e.to_string())));
        }
    });
}
/// Read them from such a file.
pub fn load_settings(link: &Link) {
    let link = link.clone();
    thread("settings", move || {
        if let Some(p) = crate::pick::settings(false) {
            link.send(Msg::Loaded(std::fs::read_to_string(p).ok().and_then(|t| Config::given(&t)).map(Box::new)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_app_file_finds_msix_and_picks_newest() {
        let base = std::env::temp_dir().join(format!("smooth-claude-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let local = base.join("Local");
        let roaming = base.join("Roaming");
        let old = roaming.join("Claude");
        let msix = local.join("Packages").join("Claude_pzs8sxrjxfjjc").join("LocalCache").join("Roaming").join("Claude");
        let other = local.join("Packages").join("Other_abc").join("LocalCache").join("Roaming").join("Claude");
        for d in [&old, &msix, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(old.join("plan-usage-history.json"), "{}").unwrap();
        // Ensure a distinct newer timestamp for the MSIX file.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let expected = msix.join("plan-usage-history.json");
        std::fs::write(&expected, "{}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(other.join("plan-usage-history.json"), "{}").unwrap();

        let found = claude_app_file_in(Some(&local), Some(&roaming)).map(|(_, p)| p);
        assert_eq!(found, Some(expected));

        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn a_slow_server_holds_up_nobody_else() {
        let pages = Mutex::new(vec![]);
        kept(&pages, "slow", || {
            // While this one is still on its way.
            assert_eq!(kept(&pages, "quick", || "b".into()), "b");
            assert_eq!(kept(&pages, "slow", || unreachable!("asked for twice")), "");
            "a".into()
        });
        for (url, text) in [("slow", "a"), ("quick", "b")] {
            assert_eq!(kept(&pages, url, || unreachable!("asked for again too soon")), text);
        }
        // Once it is old it is fetched again, and until then the last answer counts.
        pages.lock().unwrap()[0].at = Instant::now().checked_sub(std::time::Duration::from_secs(300));
        let text = kept(&pages, "slow", || {
            assert_eq!(kept(&pages, "slow", || unreachable!("asked for twice")), "a");
            "c".into()
        });
        assert_eq!(text, "c");
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    #[test]
    fn original_is_reused_or_picture_stays_in_memory() {
        let pixels = Arc::new(Pixels { w: 2, h: 1, bgra: vec![255; 8] });
        let p = PictureData { pixels: pixels.clone(), png: None, name: "shot.png".into(), shot_id: Some(2) };
        assert!(matches!(picture_target(p.clone(), Some("original.png".into()), |_| panic!("prefer the original")), PictureTarget::Original { path, shot_id: Some(2) } if path == "original.png"));
        assert!(matches!(picture_target(p, None, |_| None), PictureTarget::Memory { picture, preview } if Arc::ptr_eq(&pixels, &picture.pixels) && preview == *pixels));
    }

    #[test]
    fn explicit_save_never_writes_before_confirmation() {
        assert_eq!(save_picture(|| None, |_| panic!("do not write on cancel")).unwrap(), None);
        assert_eq!(
            save_picture(
                || Some("chosen.png".into()),
                |path| {
                    assert_eq!(path, Path::new("chosen.png"));
                    Ok(())
                }
            )
            .unwrap()
            .as_deref(),
            Some("chosen.png")
        );
    }

    #[test]
    fn original_needs_the_same_pixels_and_size_and_is_not_modified() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let dir = std::env::temp_dir().join(format!("smooth-shot-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let right = dir.join("original.png");
        let wrong = dir.join("different.png");
        let p = Pixels { w: 1, h: 1, bgra: vec![92, 53, 17, 255] };
        let bad = Pixels { w: 1, h: 1, bgra: vec![20, 20, 20, 255] };
        let encoded = os::image::encode_png(&p).unwrap();
        assert_eq!(os::image::decode(&encoded, 0).unwrap(), p);
        std::fs::write(&right, &encoded).unwrap();
        os::image::save_png(&wrong, &bad).unwrap();
        assert_eq!(matching_original(&dir, &p).as_deref(), right.to_str());
        let picture = PictureData { pixels: Arc::new(p.clone()), png: None, name: "shot.png".into(), shot_id: Some(5) };
        let target = picture_target(picture, None, |pixels| matching_screenshot(&dir, pixels, 32, None));
        assert!(matches!(target, PictureTarget::Original { path, shot_id: None } if Some(path.as_str()) == right.to_str()));
        assert_eq!(std::fs::read(&right).unwrap(), encoded);
        std::fs::remove_file(right).unwrap();
        assert!(matching_original(&dir, &p).is_none());
        std::fs::remove_file(wrong).unwrap();
        std::fs::remove_dir(dir).unwrap();
        unsafe { CoUninitialize() };
    }
}
