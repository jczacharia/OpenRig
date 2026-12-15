//! The user's TONE3000 library: tone lists, the models of a tone, and model
//! downloads into `models/Tone3000/`.
//!
//! Only what TONE3000 allows OpenRig is used: the lists of the account
//! (favorited, created, downloaded), the search (popular, trending and
//! latest are searches without words; a page is asked when the user reaches
//! the end of the one shown), and the downloads of the models the user
//! picked, one after the other at the pace of `limiter`. Nothing is
//! prefetched; a page of a list is kept in memory for `LIST_KEPT`, so that
//! going back to a list does not ask for it again; the creator, license and link of every downloaded
//! tone are kept in a `tone.json` next to its files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use tracing::warn;

use super::auth::{agent, get_json, AuthError};
use crate::plugins::scanner::{FileKind, TONE_INFO_FILE, TONE_PICTURE_FILE};
use crate::sync::MutexExt;

pub use crate::tone_info::{file_name, gear_label, FOLDER, GEARS};
use crate::tone_info::{model_file, tone_folder, ModelInfo, ToneInfo};
/// Items asked per page (the API maximum); also the models shown and ticked
/// at once in a tone, as TONE3000 asks
pub const PAGE_SIZE: u32 = 25;

/// A list of tones
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Favorites,
    Created,
    /// Downloaded with the account, from any app or tone3000.com
    Downloaded,
    Popular,
    Trending,
    Latest,
}

impl List {
    pub const ALL: [List; 6] = [
        List::Favorites,
        List::Created,
        List::Downloaded,
        List::Popular,
        List::Trending,
        List::Latest,
    ];

    /// The account's lists have an endpoint each. The others are searches
    /// without words, in an order: the trending and latest endpoints stop
    /// at 10 tones and take no filter
    fn source(self) -> Result<&'static str, Sort> {
        match self {
            List::Favorites => Ok("/tones/favorited"),
            List::Created => Ok("/tones/created"),
            List::Downloaded => Ok("/tones/downloaded"),
            List::Popular => Err(Sort::Popular),
            List::Trending => Err(Sort::Trending),
            List::Latest => Err(Sort::Newest),
        }
    }
}

/// Order of a search without words (with words: the best match first)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Trending,
    Popular,
    Newest,
}

impl Sort {
    /// API value
    fn id(self) -> &'static str {
        match self {
            Sort::Trending => "trending",
            Sort::Popular => "downloads-all-time",
            Sort::Newest => "newest",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Creator {
    pub username: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default, skip_serializing)]
    pub is_verified: bool,
}

/// A tone (a capture pack: one or more models of a piece of gear)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tone {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub gear: String,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub user: Option<Creator>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub models_count: u32,
    #[serde(default)]
    pub a1_models_count: u32,
    #[serde(default)]
    pub a2_models_count: u32,
    #[serde(default)]
    pub custom_models_count: u32,
    #[serde(default)]
    pub irs_count: u32,
    #[serde(default)]
    pub sizes: Option<Vec<String>>,
    /// Pictures of the gear, the first one is the tone's
    #[serde(default)]
    pub images: Option<Vec<String>>,
}

impl Tone {
    pub fn creator(&self) -> &str {
        self.user
            .as_ref()
            .map(|u| u.username.as_str())
            .unwrap_or("unknown")
    }

    /// The tone's picture, if any
    pub fn image(&self) -> Option<&str> {
        self.images
            .as_ref()?
            .first()
            .map(String::as_str)
            .filter(|u| !u.is_empty())
    }

    /// The creator's avatar, if any
    pub fn avatar(&self) -> Option<&str> {
        self.user
            .as_ref()?
            .avatar_url
            .as_deref()
            .filter(|u| !u.is_empty())
    }

    /// Kind of the tone's files, `None` when no block of this build loads
    /// its format
    pub fn kind(&self) -> Option<FileKind> {
        FileKind::playable(&self.format)
    }

    pub fn supported(&self) -> bool {
        self.kind().is_some()
    }

    /// Link to the tone page
    pub fn page_url(&self) -> String {
        self.url
            .clone()
            .unwrap_or_else(|| format!("{}/tones/{}", super::WEBSITE, self.id))
    }

    /// Where this tone's files go, relative to the models dir
    pub fn folder(&self) -> PathBuf {
        tone_folder(&self.gear, &self.title, self.id)
    }
}

/// One model file of a tone
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing)]
    pub model_url: String,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub architecture_version: Option<String>,
    /// Tone the model belongs to
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_id: Option<u64>,
}

impl Model {
    /// File path relative to the models dir. The id keeps apart models of
    /// a tone with the same name (A1 and A2 captures, sizes)
    pub fn relative_path(&self, tone: &Tone) -> Option<PathBuf> {
        let extension = tone.kind()?.extension();
        Some(
            tone.folder()
                .join(model_file(&self.name, self.id, extension)),
        )
    }

    /// "A2", "A1 · lite", "IR"…
    pub fn description(&self, tone: &Tone) -> String {
        let mut parts = Vec::new();
        if tone.format == "ir" {
            parts.push("IR".to_string());
        } else {
            match self.architecture_version.as_deref() {
                Some("2") => parts.push("A2".into()),
                Some("custom") => parts.push("Custom".into()),
                _ => parts.push("A1".into()),
            }
        }
        if let Some(size) = self.size.as_deref().filter(|s| !s.is_empty()) {
            parts.push(size.to_string());
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Deserialize)]
struct ListResponse<T> {
    data: Vec<T>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    total_pages: Option<u32>,
}

/// One page of a list
pub struct Page {
    pub tones: Vec<Tone>,
    pub page: u32,
    pub has_more: bool,
}

/// What a list or a search is narrowed to (API values, nothing set for all)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub gear: Option<String>,
    /// Format a block can load ("nam", "ir"), when opened from one
    pub format: Option<String>,
    /// Tones with a calibrated model: the search only, a tone does not say it
    pub calibrated: bool,
    /// Tones of verified creators
    pub verified: bool,
}

impl Filter {
    /// Whether `tone` passes: the account's lists only filter by gear, so
    /// the answer is filtered here too
    pub fn keeps(&self, tone: &Tone) -> bool {
        self.gear.as_ref().is_none_or(|g| tone.gear == *g)
            && self.format.as_ref().is_none_or(|f| tone.format == *f)
            && (!self.verified || tone.user.as_ref().is_some_and(|u| u.is_verified))
    }
}

/// How long a page of a list is kept: going back and forth between lists
/// and gears does not ask TONE3000 again, a list left for longer is fresh
const LIST_KEPT: Duration = Duration::from_secs(5 * 60);

/// Pages of lists asked lately, by request path: when, and the answer
static LISTS: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
type Kept = HashMap<String, (Instant, ListResponse<Tone>)>;

/// Forget the pages kept: the lists are asked again (refresh, another account)
pub fn forget_lists() {
    LISTS.locked().clear();
}

/// A page of tones, from the ones kept when it was asked lately
fn tones(token: &str, path: &str) -> Result<ListResponse<Tone>, AuthError> {
    {
        let mut lists = LISTS.locked();
        lists.retain(|_, (asked, _)| asked.elapsed() < LIST_KEPT);
        if let Some((_, page)) = lists.get(path) {
            return Ok(page.clone());
        }
    }
    let page: ListResponse<Tone> = get_json(token, path)?;
    LISTS
        .locked()
        .insert(path.to_string(), (Instant::now(), page.clone()));
    Ok(page)
}

/// Fetch one page of `list`, narrowed by `filter`
pub fn list(token: &str, list: List, filter: &Filter, page: u32) -> Result<Page, AuthError> {
    let path = match list.source() {
        Ok(path) => path,
        Err(sort) => return search(token, "", filter, Some(sort), page),
    };
    let mut path = format!("{path}?page={page}&page_size={PAGE_SIZE}");
    if let Some(gear) = &filter.gear {
        path += &format!("&gear={}", encode(gear));
    }
    let response = tones(token, &path)?;
    let mut tones = response.data;
    tones.retain(|t| filter.keeps(t));
    let page = response.page.unwrap_or(page);
    Ok(Page {
        tones,
        page,
        has_more: page < response.total_pages.unwrap_or(0),
    })
}

/// One page of the tones matching `query`, narrowed by `filter`, in the
/// order of `sort` (`None`: best match with words, trending without)
pub fn search(
    token: &str,
    query: &str,
    filter: &Filter,
    sort: Option<Sort>,
    page: u32,
) -> Result<Page, AuthError> {
    let response = tones(token, &search_path(query, filter, sort, page))?;
    let page = response.page.unwrap_or(page);
    Ok(Page {
        tones: response.data,
        page,
        has_more: page < response.total_pages.unwrap_or(0),
    })
}

fn search_path(query: &str, filter: &Filter, sort: Option<Sort>, page: u32) -> String {
    let mut path = format!(
        "/tones/search?query={}&page={page}&page_size={PAGE_SIZE}",
        encode(query.trim())
    );
    let mut add = |name: &str, value: &str| {
        if !value.is_empty() {
            path += &format!("&{name}={}", encode(value));
        }
    };
    add("sort", sort.map(Sort::id).unwrap_or_default());
    add("gears", filter.gear.as_deref().unwrap_or_default());
    add("format", filter.format.as_deref().unwrap_or_default());
    add("calibrated", if filter.calibrated { "true" } else { "" });
    add("verified", if filter.verified { "true" } else { "" });
    path
}

/// Percent-encode a query parameter
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Pages of models read at most per set: bounds a tone whose answer
/// never ends (25 per page)
const MAX_MODEL_PAGES: u32 = 40;

/// Every model of a tone. The API leaves A2 models out unless asked, so
/// both sets are requested.
pub fn models(token: &str, tone: &Tone) -> Result<Vec<Model>, AuthError> {
    let mut queries = vec![""];
    if tone.format != "ir" && tone.a2_models_count > 0 {
        queries.push("&architecture=2");
        if tone
            .a1_models_count
            .saturating_add(tone.custom_models_count)
            == 0
        {
            queries.remove(0);
        }
    }
    let mut models = Vec::new();
    for query in queries {
        let mut page = 1;
        loop {
            let path = format!(
                "/models?tone_id={}&page={page}&page_size={PAGE_SIZE}{query}",
                tone.id
            );
            let response: ListResponse<Model> = get_json(token, &path)?;
            let empty = response.data.is_empty();
            models.extend(response.data);
            if empty || page >= response.total_pages.unwrap_or(0) {
                break;
            }
            if page >= MAX_MODEL_PAGES {
                warn!(tone = tone.id, pages = page, "Tone models cut short");
                break;
            }
            page += 1;
        }
    }
    models.sort_by_key(|m| m.name.to_lowercase());
    models.dedup_by_key(|m| m.id);
    Ok(models)
}

/// An API answer for one item, bare or wrapped in `data`
#[derive(Deserialize)]
#[serde(untagged)]
enum One<T> {
    Wrapped { data: T },
    Plain(T),
}

impl<T> One<T> {
    fn into_inner(self) -> T {
        match self {
            One::Wrapped { data } | One::Plain(data) => data,
        }
    }
}

/// One tone, by id (`GET /tones/{id}`)
pub fn tone(token: &str, id: u64) -> Result<Tone, AuthError> {
    get_json::<One<Tone>>(token, &format!("/tones/{id}")).map(One::into_inner)
}

/// One model, by id (`GET /models/{id}`)
pub fn model(token: &str, id: u64) -> Result<Model, AuthError> {
    get_json::<One<Model>>(token, &format!("/models/{id}")).map(One::into_inner)
}

/// Download one model of a tone named by a shared rig: by its id, else by
/// its name among the models of the tone. Returns its path relative to
/// `models_dir`, where the library would have put it. Waits for its turn
/// in `limiter` before the download.
pub fn download_for_rig(
    token: &str,
    models_dir: &Path,
    tone_id: u64,
    model_id: Option<u64>,
    model_name: &str,
) -> Result<PathBuf> {
    let tone = tone(token, tone_id)?;
    if !tone.supported() {
        bail!(
            "The {} format is not supported by this OpenRig",
            tone.format
        );
    }
    let model = match model_id {
        Some(id) => model(token, id)?,
        None => models(token, &tone)?
            .into_iter()
            .find(|m| m.name == model_name)
            .ok_or_else(|| anyhow!("{model_name} is no longer in {}", tone.title))?,
    };
    if model.tone_id.is_some_and(|id| id != tone.id) {
        bail!("Model {} is not part of {}", model.name, tone.title);
    }
    if let Some(relative) = model.relative_path(&tone) {
        if models_dir.join(&relative).is_file() {
            return Ok(relative);
        }
    }
    super::limiter::acquire(None);
    download(token, models_dir, &tone, &model)
}

/// Largest model or IR file accepted (NAM models are a few MB at most)
const MAX_MODEL_BYTES: u64 = 64 << 20;

/// Time for the body of a model download
const DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Download one model into `models_dir`; returns its path relative to it.
/// An existing file is kept. The caller waits for its turn in `limiter`
/// first.
pub fn download(token: &str, models_dir: &Path, tone: &Tone, model: &Model) -> Result<PathBuf> {
    let relative = model
        .relative_path(tone)
        .ok_or_else(|| anyhow!("The {} format is not supported yet", tone.format))?;
    let path = models_dir.join(&relative);
    if path.is_file() {
        return Ok(relative);
    }
    // The token goes with the request: only ever send it to TONE3000
    if !model.model_url.starts_with(&format!("{}/", super::WEBSITE)) {
        bail!("Unexpected download address for {}", model.name);
    }
    let dir = path.parent().unwrap_or(models_dir);
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;

    // A large model over a weak Wi-Fi link takes longer than an API call,
    // as long as data keeps coming
    let request = crate::https::body_timeout(agent().get(&model.model_url), DOWNLOAD_TIMEOUT);
    let response = request
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|e| anyhow!("Cannot reach TONE3000: {e}"))?;
    match response.status().as_u16() {
        200..=299 => {}
        401 => bail!(AuthError::Revoked),
        status => bail!("Download of {} failed (HTTP {status})", model.name),
    }
    // Bounded: /data also holds the system's state (network, clock)
    let body = response.into_body().into_reader();
    crate::download::save(
        body,
        crate::download::Expected::AtMost(MAX_MODEL_BYTES),
        &path,
        &model.name,
        |_, _| {},
    )
    .with_context(|| format!("Download of {} failed", model.name))?;

    // Written once a model is there: it marks the tone as downloaded. The
    // models already noted in it are kept.
    let mut info = ToneInfo::read(dir).unwrap_or_default();
    info.id = tone.id;
    info.title = tone.title.clone();
    info.creator = tone.creator().to_string();
    info.license = tone.license.clone();
    info.url = tone.page_url();
    info.gear = tone.gear.clone();
    info.format = tone.format.clone();
    info.image = tone.image().map(str::to_string);
    info.source = "Downloaded from TONE3000 (https://www.tone3000.com)".into();
    if let Some(file) = path.file_name().and_then(|f| f.to_str()) {
        info.add_model(ModelInfo {
            id: model.id,
            name: model.name.clone(),
            file: file.to_string(),
        });
    }
    info.write(dir)?;
    save_picture(models_dir, tone);
    Ok(relative)
}

/// Side tone pictures are fetched at, and kept at with a downloaded tone
/// (drawn at 48 px in the lists, 88 px in the tone sheet and the block
/// editor)
pub const PICTURE_SIDE: u32 = 96;

/// Keep the tone's picture with its models, for its block on stage (no
/// network there); returns whether it was saved now. Optional: the models
/// work without it.
pub fn save_picture(models_dir: &Path, tone: &Tone) -> bool {
    let dir = models_dir.join(tone.folder());
    let path = dir.join(TONE_PICTURE_FILE);
    let Some(url) = tone.image() else {
        return false;
    };
    if path.is_file() || !dir.join(TONE_INFO_FILE).is_file() {
        return false;
    }
    let saved = super::images::fetch(url, PICTURE_SIDE)
        .and_then(|picture| super::images::encode_png(&picture))
        .and_then(|data| crate::persist::write_atomic(&path, &data));
    match saved {
        Ok(()) => true,
        Err(e) => {
            warn!(tone = %tone.title, error = format_args!("{e:#}"), "Tone picture not saved");
            false
        }
    }
}

/// Whether some model of this tone is on the pedalboard
pub fn is_downloaded(models_dir: &Path, tone: &Tone) -> bool {
    models_dir
        .join(tone.folder())
        .join(TONE_INFO_FILE)
        .is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(format: &str) -> Tone {
        Tone {
            id: 42,
            title: "Fender: Twin/Reverb?".into(),
            gear: "amp".into(),
            format: format.into(),
            ..Default::default()
        }
    }

    #[test]
    fn builds_portable_paths() {
        let model = Model {
            id: 1,
            name: "Clean <bright>".into(),
            model_url: String::new(),
            size: Some("lite".into()),
            architecture_version: Some("2".into()),
            tone_id: None,
        };
        let path = model.relative_path(&tone("ir")).unwrap();
        assert_eq!(
            path,
            Path::new("Tone3000/Amps/Fender- Twin-Reverb- [42]/Clean -bright- [1].wav")
        );
        assert_eq!(model.description(&tone("nam")), "A2 · lite");
        assert!(model.relative_path(&tone("proteus")).is_none());
        assert_eq!(file_name(" ..  "), "untitled");
    }

    #[test]
    fn supports_the_formats_this_build_plays() {
        let model = Model {
            id: 3,
            name: "Crunch".into(),
            model_url: String::new(),
            size: None,
            architecture_version: None,
            tone_id: None,
        };
        let nam = cfg!(feature = "nam");
        assert!(tone("ir").supported());
        assert_eq!(tone("nam").supported(), nam);
        assert_eq!(
            model.relative_path(&tone("nam")),
            nam.then(|| PathBuf::from("Tone3000/Amps/Fender- Twin-Reverb- [42]/Crunch [3].nam"))
        );
        assert!(!tone("aida-x").supported());
    }

    #[test]
    fn parses_single_items_bare_or_wrapped() {
        let bare: One<Model> =
            serde_json::from_str(r#"{"id": 7, "name": "Crunch", "tone_id": 3}"#).unwrap();
        let wrapped: One<Model> =
            serde_json::from_str(r#"{"data": {"id": 7, "name": "Crunch"}}"#).unwrap();
        assert_eq!(bare.into_inner().tone_id, Some(3));
        assert_eq!(wrapped.into_inner().id, 7);
    }

    #[test]
    fn parses_api_lists() {
        let page = r#"{"data":[{"id":7,"title":"Cab","gear":"cab","format":"ir",
            "user":{"username":"bob","avatar_url":"https://api.tone3000.com/a.jpg"},
            "license":"t3k","irs_count":4,"sizes":null,"images":["https://api.tone3000.com/i.jpg"],
            "makes":[{"id":1,"name":"Orange"}]}],"page":1,"page_size":25,"total":1,"total_pages":1}"#;
        let response: ListResponse<Tone> = serde_json::from_str(page).unwrap();
        let tone = &response.data[0];
        assert_eq!((tone.creator(), tone.gear.as_str()), ("bob", "cab"));
        assert!(tone.supported());
        assert_eq!(tone.image(), Some("https://api.tone3000.com/i.jpg"));
        assert_eq!(tone.avatar(), Some("https://api.tone3000.com/a.jpg"));
        // An answer without pagination fields has no next page
        let short: ListResponse<Tone> = serde_json::from_str(r#"{"data":[]}"#).unwrap();
        assert_eq!(short.total_pages, None);
    }

    #[test]
    fn filters_by_gear_and_format() {
        let mut spring = tone("ir");
        spring.gear = "outboard".into();
        let all = Filter::default();
        let irs = Filter {
            format: Some("ir".into()),
            ..Filter::default()
        };
        let pedals = Filter {
            gear: Some("pedal".into()),
            format: Some("nam".into()),
            ..Filter::default()
        };
        assert!(all.keeps(&spring));
        assert!(irs.keeps(&spring));
        assert!(!irs.keeps(&tone("nam")));
        assert!(!pedals.keeps(&spring));
        assert_eq!(
            search_path("spring", &irs, None, 1),
            "/tones/search?query=spring&page=1&page_size=25&format=ir"
        );
        assert_eq!(
            search_path("klon", &pedals, Some(Sort::Newest), 2),
            "/tones/search?query=klon&page=2&page_size=25&sort=newest&gears=pedal&format=nam"
        );
    }

    #[test]
    fn searches_in_an_order_with_the_switches() {
        // The parameters tone3000.com sends for the same choices
        let filter = Filter {
            gear: Some("amp-cab".into()),
            format: Some("nam".into()),
            calibrated: true,
            verified: true,
        };
        assert_eq!(
            search_path("", &filter, Some(Sort::Popular), 1),
            "/tones/search?query=&page=1&page_size=25&sort=downloads-all-time&gears=amp-cab\
             &format=nam&calibrated=true&verified=true"
        );
        // The account's lists are filtered here: verified creators only
        let verified = Filter {
            verified: true,
            ..Filter::default()
        };
        let mut jcm: Tone = serde_json::from_str(
            r#"{"id":1,"title":"JCM","user":{"username":"2dor","is_verified":true}}"#,
        )
        .unwrap();
        assert!(verified.keeps(&jcm));
        jcm.user = None;
        assert!(!verified.keeps(&jcm));
        assert!(Filter::default().keeps(&jcm));
    }

    #[test]
    fn keeps_the_pages_asked_lately() {
        let page = ListResponse {
            data: vec![tone("nam")],
            page: Some(1),
            total_pages: Some(3),
        };
        LISTS
            .locked()
            .insert("/kept".into(), (Instant::now(), page.clone()));
        // No request is sent for a page kept: the token is not even looked at
        let kept = tones("", "/kept").map(|p| p.data.len());
        assert!(matches!(kept, Ok(1)));
        // Too old: dropped at the next look
        if let Some(long_ago) = Instant::now().checked_sub(LIST_KEPT) {
            let mut lists = LISTS.locked();
            lists.insert("/old".into(), (long_ago, page));
            lists.retain(|_, (asked, _)| asked.elapsed() < LIST_KEPT);
            assert!(!lists.contains_key("/old"));
        }
        forget_lists();
        assert!(LISTS.locked().is_empty());
    }

    #[test]
    fn encodes_search_queries() {
        assert_eq!(encode("5150 red"), "5150%20red");
        assert_eq!(encode("AC/30 & co"), "AC%2F30%20%26%20co");
        assert_eq!(encode("Écho"), "%C3%89cho");
    }

    #[test]
    fn spots_downloaded_tones() {
        let dir = std::env::temp_dir().join(format!("pedalboard-t3k-{}", std::process::id()));
        let tone = tone("ir");
        assert!(!is_downloaded(&dir, &tone));
        std::fs::create_dir_all(dir.join(tone.folder())).unwrap();
        std::fs::write(dir.join(tone.folder()).join("tone.json"), "{}").unwrap();
        assert!(is_downloaded(&dir, &tone));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
