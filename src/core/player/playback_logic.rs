//! Pure-Rust playback helper logic inherited 100% from `Stream-Tube-Desktop`'s
//! `player/controller.rs`, decoupled from GPUI (`Rgba` -> [`Rgb`], no `cx`).
use crate::core::api::services::Segment;
use crate::core::api::streams;
use crate::core::api::types::{CaptionTrack, StreamFormat, StreamInfo, VideoItem};
use std::collections::HashSet;

/// Pure RGB color replacing GPUI's `Rgba` for ambient video glow in TUI frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn to_tuple(self) -> (u8, u8, u8) {
        (self.r, self.g, self.b)
    }
}

/// Average colour of a BGRA frame from a sparse sample grid, slightly brightened
/// so dark scenes still give a visible glow on TUI borders.
pub fn average_color(data: &[u8], w: u32, h: u32) -> Option<Rgb> {
    if w < 4 || h < 4 || data.len() < (w * h * 4) as usize {
        return None;
    }
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for gy in 0..12 {
        for gx in 0..16 {
            let x = (w - 1) * gx / 15;
            let y = (h - 1) * gy / 11;
            let i = ((y * w + x) * 4) as usize;
            b += data[i] as u64;
            g += data[i + 1] as u64;
            r += data[i + 2] as u64;
            n += 1;
        }
    }
    let to_u8 = |v: u64| (((v as f32 / n as f32) * 1.25).min(255.0).round()) as u8;
    Some(Rgb::new(to_u8(r), to_u8(g), to_u8(b)))
}

/// The caption margin (mpv's 720-line scale) while the controls are hidden.
pub const CAPTION_MARGIN: u32 = 40;
pub const CAPTION_SIDE_MARGIN: u32 = 48;

pub const EQ_PRESETS: &[(&str, &str, &str)] = &[
    ("flat", "Off", ""),
    (
        "bass",
        "Bass boost",
        "equalizer=f=60:width_type=o:w=1.5:g=6,equalizer=f=150:width_type=o:w=1.5:g=4",
    ),
    (
        "voice",
        "Voice",
        "equalizer=f=300:width_type=o:w=1.5:g=-3,equalizer=f=1500:width_type=o:w=2:g=4,equalizer=f=3500:width_type=o:w=1.5:g=3",
    ),
    (
        "treble",
        "Treble boost",
        "equalizer=f=4000:width_type=o:w=1.5:g=4,equalizer=f=10000:width_type=o:w=1.5:g=6",
    ),
    (
        "warm",
        "Warm",
        "equalizer=f=100:width_type=o:w=1.5:g=3,equalizer=f=8000:width_type=o:w=1.5:g=-3",
    ),
];

pub fn eq_label(id: &str) -> &'static str {
    EQ_PRESETS
        .iter()
        .find(|&&(k, _, _)| k == id)
        .map(|&(_, l, _)| l)
        .unwrap_or("Off")
}

pub fn eq_filter(id: &str) -> &'static str {
    EQ_PRESETS
        .iter()
        .find(|&&(k, _, _)| k == id)
        .map(|&(_, _, f)| f)
        .unwrap_or("")
}

pub fn loudness_gain_db(loudness_db: Option<f64>) -> Option<f64> {
    loudness_db
        .filter(|db| db.is_finite() && *db > 0.0)
        .map(|db| -db.min(24.0))
}

/// mpv `af` chain: the equalizer preset plus optional static loudness gain.
pub fn audio_filter(eq: &str, normalize: bool, loudness_db: Option<f64>) -> String {
    let eq = eq_filter(eq);
    let volume = normalize
        .then(|| loudness_gain_db(loudness_db))
        .flatten()
        .map(|db| format!("volume={db:.2}dB"));
    match (eq.is_empty(), volume) {
        (true, None) => String::new(),
        (false, None) => eq.to_string(),
        (true, Some(v)) => v,
        (false, Some(v)) => format!("{eq},{v}"),
    }
}

fn strip_orig_suffix(code: &str) -> &str {
    code.strip_suffix("-orig").unwrap_or(code)
}

fn lang_matches(track: &str, target: &str) -> bool {
    let track = strip_orig_suffix(track);
    let target = strip_orig_suffix(target);
    if target.is_empty() {
        return false;
    }
    if track.eq_ignore_ascii_case(target) {
        return true;
    }
    if track.len() > target.len()
        && track
            .get(..target.len())
            .map(|p| p.eq_ignore_ascii_case(target))
            .unwrap_or(false)
        && track.as_bytes().get(target.len()) == Some(&b'-')
    {
        return true;
    }
    if let Some((t_base, _)) = target.split_once('-') {
        if track.eq_ignore_ascii_case(t_base) {
            return true;
        }
        if track.len() > t_base.len()
            && track
                .get(..t_base.len())
                .map(|p| p.eq_ignore_ascii_case(t_base))
                .unwrap_or(false)
            && track.as_bytes().get(t_base.len()) == Some(&b'-')
        {
            return true;
        }
    }
    false
}

fn pick_for_lang(captions: &[CaptionTrack], target: &str) -> Option<usize> {
    let target_clean = strip_orig_suffix(target);
    captions
        .iter()
        .position(|c| !c.auto && strip_orig_suffix(&c.lang).eq_ignore_ascii_case(target_clean))
        .or_else(|| captions.iter().position(|c| !c.auto && lang_matches(&c.lang, target)))
        .or_else(|| {
            captions
                .iter()
                .position(|c| c.auto && strip_orig_suffix(&c.lang).eq_ignore_ascii_case(target_clean))
        })
        .or_else(|| captions.iter().position(|c| c.auto && lang_matches(&c.lang, target)))
}

fn base_lang(code: &str) -> String {
    strip_orig_suffix(code)
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn clean_for_lang_detect(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(1024));
    for token in text.split_whitespace().take(180) {
        let low = token.to_ascii_lowercase();
        if low.starts_with("http://")
            || low.starts_with("https://")
            || low.starts_with("www.")
            || low.contains(".com")
            || low.contains(".org")
            || low.contains(".net")
            || low.contains("youtu.be")
            || token.starts_with('@')
        {
            continue;
        }
        out.push_str(token);
        out.push(' ');
    }
    out
}

fn score_text_for_lang(text: &str, base: &str) -> i32 {
    let mut score = 0i32;

    let mut hangul = 0i32;
    let mut kana = 0i32;
    let mut cjk = 0i32;
    let mut cyrillic = 0i32;
    let mut uk_chars = 0i32;
    let mut arabic = 0i32;
    let mut persian_chars = 0i32;
    let mut urdu_chars = 0i32;
    let mut greek = 0i32;
    let mut hebrew = 0i32;
    let mut devanagari = 0i32;
    let mut thai = 0i32;
    let mut tr_strong = 0i32;
    let mut tr_soft = 0i32;
    let mut az_chars = 0i32;
    let mut es_chars = 0i32;
    let mut de_chars = 0i32;
    let mut pt_chars = 0i32;
    let mut fr_chars = 0i32;
    let mut pl_chars = 0i32;
    let mut vi_chars = 0i32;

    for ch in text.chars() {
        match ch {
            '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' => hangul += 1,
            '\u{3040}'..='\u{30FF}' => kana += 1,
            '\u{4E00}'..='\u{9FFF}' => cjk += 1,
            '\u{0400}'..='\u{04FF}' => {
                cyrillic += 1;
                if matches!(ch, 'ї' | 'Ї' | 'є' | 'Є' | 'і' | 'І' | 'ґ' | 'Ґ') {
                    uk_chars += 1;
                }
            }
            '\u{0600}'..='\u{06FF}' => {
                arabic += 1;
                if matches!(ch, 'پ' | 'چ' | 'ژ' | 'گ' | 'ی' | 'ک') {
                    persian_chars += 1;
                }
                if matches!(ch, 'ٹ' | 'ڈ' | 'ڑ' | 'ں' | 'ے') {
                    urdu_chars += 1;
                }
            }
            '\u{0370}'..='\u{03FF}' => greek += 1,
            '\u{0590}'..='\u{05FF}' => hebrew += 1,
            '\u{0900}'..='\u{097F}' => devanagari += 1,
            '\u{0E00}'..='\u{0E7F}' => thai += 1,
            'ğ' | 'Ğ' | 'ş' | 'Ş' | 'ı' | 'İ' => tr_strong += 1,
            'ç' | 'Ç' | 'ö' | 'Ö' | 'ü' | 'Ü' => tr_soft += 1,
            'ə' | 'Ə' => az_chars += 1,
            'ñ' | 'Ñ' | '¿' | '¡' => es_chars += 1,
            'ß' => de_chars += 2,
            'ä' | 'Ä' => de_chars += 1,
            'ã' | 'Ã' | 'õ' | 'Õ' => pt_chars += 1,
            'é' | 'è' | 'ê' | 'ë' | 'à' | 'ù' | 'ô' | 'î' | 'œ' => fr_chars += 1,
            'ł' | 'Ł' | 'ś' | 'Ś' | 'ź' | 'Ź' | 'ż' | 'Ż' | 'ć' | 'Ć' | 'ń' | 'Ń' | 'ą' | 'ę' => {
                pl_chars += 1
            }
            'ă' | 'đ' | 'ơ' | 'ư' | 'ệ' | 'ộ' | 'ữ' | 'ả' | 'ẻ' | 'ổ' | 'ớ' | 'ờ' | 'ứ' | 'ừ' => {
                vi_chars += 1
            }
            _ => {}
        }
    }

    match base {
        "ko" => return hangul * 4,
        "ja" => return kana * 5 + if kana > 0 { cjk } else { 0 },
        "zh" => return if kana == 0 && hangul == 0 { cjk * 3 } else { 0 },
        "ru" => return if uk_chars == 0 { cyrillic * 3 } else { cyrillic },
        "uk" => return uk_chars * 6 + if uk_chars > 0 { cyrillic } else { 0 },
        "bg" | "sr" | "be" | "mk" | "kk" | "ky" | "mn" => return cyrillic * 2,
        "ar" => {
            return if persian_chars == 0 && urdu_chars == 0 {
                arabic * 3
            } else {
                arabic
            };
        }
        "fa" => return persian_chars * 5 + if persian_chars > 0 { arabic } else { 0 },
        "ur" => return urdu_chars * 5 + if urdu_chars > 0 { arabic } else { 0 },
        "el" => return greek * 4,
        "iw" | "he" => return hebrew * 4,
        "hi" | "mr" | "ne" => return devanagari * 4,
        "th" => return thai * 4,
        "az" => score += az_chars * 8 + tr_strong * 2,
        "tr" => score += tr_strong * 5 + tr_soft,
        "es" => score += es_chars * 5,
        "de" => score += de_chars * 4 + tr_soft,
        "pt" => score += pt_chars * 5,
        "fr" => score += fr_chars * 2,
        "pl" => score += pl_chars * 5,
        "vi" => score += vi_chars * 5,
        _ => {}
    }

    let stopwords: &[&str] = match base {
        "tr" => &[
            "ve", "bir", "bu", "için", "icin", "ile", "ama", "değil", "degil", "nasıl", "nasil",
            "nedir", "neden", "gibi", "daha", "çok", "cok", "var", "yok", "ben", "sen", "biz",
            "siz", "olan", "olarak", "çünkü", "cunku", "kadar", "şimdi", "simdi", "yeni", "bölüm",
            "bolum", "izle", "kanal", "her", "şey", "sey", "son", "böyle", "boyle", "şu", "su",
            "benim", "senin", "bizim", "oldu", "olur", "olacak", "yapmak", "yaptım", "yaptim",
        ],
        "en" => &[
            "the", "and", "you", "that", "this", "with", "for", "are", "was", "have", "from",
            "your", "what", "how", "why", "when", "where", "about", "into", "just", "like",
            "more", "will", "can", "all", "not", "but", "they", "their", "our", "out", "who",
            "here", "there", "been", "were", "would", "could", "should", "every",
        ],
        "es" => &[
            "que", "los", "las", "por", "para", "con", "una", "uno", "del", "como", "pero",
            "más", "mas", "muy", "este", "esta", "todo", "porque", "cuando", "sobre", "desde",
            "hasta", "donde", "sin", "sus", "ese", "esa", "esto", "qué", "cómo",
        ],
        "fr" => &[
            "les", "des", "une", "pour", "dans", "avec", "pas", "que", "qui", "sur", "est",
            "sont", "plus", "tout", "mais", "comme", "vous", "nous", "cette", "aussi", "bien",
            "faire", "aux", "être", "avoir", "comment", "pourquoi",
        ],
        "de" => &[
            "der", "die", "das", "und", "ist", "ein", "eine", "mit", "für", "fur", "auf",
            "nicht", "von", "den", "dem", "sich", "des", "wie", "auch", "aber", "oder", "wenn",
            "noch", "nur", "über", "uber", "nach", "wir", "ihr", "warum",
        ],
        "pt" => &[
            "que", "não", "nao", "para", "com", "uma", "por", "mais", "como", "mas", "foi",
            "são", "sao", "isso", "este", "esta", "você", "voce", "dos", "das", "tem", "muito",
            "tudo", "pelo", "pela", "porque", "quando",
        ],
        "it" => &[
            "che", "non", "per", "con", "una", "sono", "della", "delle", "degli", "questo",
            "questa", "come", "più", "piu", "anche", "tutto", "nella", "essere", "stato",
            "molto", "perché", "perche", "dove",
        ],
        "pl" => &[
            "nie", "się", "sie", "jest", "jak", "tak", "ale", "czy", "dla", "przez", "tylko",
            "bardzo", "ten", "tego", "tej", "wszystko", "może", "moze", "dlaczego",
        ],
        "nl" => &[
            "het", "een", "van", "voor", "met", "niet", "dat", "zijn", "naar", "ook", "maar",
            "nog", "wel", "deze", "over", "worden", "mijn", "wat", "waarom",
        ],
        "id" | "ms" => &[
            "yang", "dan", "ini", "untuk", "dengan", "tidak", "dari", "pada", "akan", "bisa",
            "saya", "kamu", "ada", "juga", "dalam", "atau", "tapi", "kenapa", "bagaimana",
        ],
        _ => &[],
    };

    if !stopwords.is_empty() {
        for raw_word in text.split(|c: char| !c.is_alphabetic()) {
            if raw_word.len() < 2 {
                continue;
            }
            let w = raw_word.to_lowercase();
            if stopwords.contains(&w.as_str()) {
                score += 3;
            }
        }
    }
    score
}

fn infer_caption_lang_from_text(info: &StreamInfo) -> Option<String> {
    let title = clean_for_lang_detect(&info.title);
    let desc = clean_for_lang_detect(&info.description);
    if title.is_empty() && desc.is_empty() {
        return None;
    }

    let mut bases: Vec<String> = Vec::new();
    for c in &info.captions {
        let b = base_lang(&c.lang);
        if !b.is_empty() && !bases.contains(&b) {
            bases.push(b);
        }
    }
    if bases.len() < 2 {
        return None;
    }

    let mut best: Option<(String, i32)> = None;
    let mut second_score = 0i32;

    for b in bases {
        let s = score_text_for_lang(&title, &b) * 2 + score_text_for_lang(&desc, &b);
        match &best {
            None => best = Some((b, s)),
            Some((_, bs)) if s > *bs => {
                second_score = *bs;
                best = Some((b, s));
            }
            Some(_) => {
                if s > second_score {
                    second_score = s;
                }
            }
        }
    }

    let (lang, best_score) = best?;
    if best_score >= 6 && (best_score >= second_score * 2 || best_score >= second_score + 6) {
        Some(lang)
    } else {
        None
    }
}

/// Picks the best caption track index for `pref` (either a language code like `"en"`
/// or `crate::core::locale::ORIGINAL_CAPTION_LANG` for the video's original language).
pub fn pick_caption(info: &StreamInfo, pref: &str) -> Option<usize> {
    if info.captions.is_empty() {
        return None;
    }
    if pref.eq_ignore_ascii_case(crate::core::locale::ORIGINAL_CAPTION_LANG) {
        let text_lang = infer_caption_lang_from_text(info);

        if let Some(orig) = info.original_language.as_deref()
            && let Some(i) = pick_for_lang(&info.captions, orig)
        {
            if info.captions[i].auto
                && let Some(tl) = text_lang.as_deref()
                && !lang_matches(orig, tl)
                && let Some(manual_i) = info
                    .captions
                    .iter()
                    .position(|c| !c.auto && lang_matches(&c.lang, tl))
            {
                return Some(manual_i);
            }
            return Some(i);
        }

        if let Some(tl) = text_lang.as_deref()
            && let Some(i) = pick_for_lang(&info.captions, tl)
        {
            return Some(i);
        }

        if let Some(i) = info.default_caption_index.filter(|&i| i < info.captions.len()) {
            return Some(i);
        }

        if let Some(asr) = info
            .captions
            .iter()
            .find(|c| c.auto && c.lang.ends_with("-orig"))
            .or_else(|| info.captions.iter().find(|c| c.auto))
            && let Some(i) = pick_for_lang(&info.captions, &asr.lang)
        {
            return Some(i);
        }

        return Some(0);
    }
    pick_for_lang(&info.captions, pref)
}

pub const CAPTION_FONTS: &[(&str, &str)] = &[
    ("sans", "Sans-serif"),
    ("serif", "Serif"),
    ("mono", "Monospace"),
    ("casual", "Casual"),
];
pub const CAPTION_SIZE_MIN: u32 = 22;
pub const CAPTION_SIZE_MAX: u32 = 64;
const CAPTION_SIZE_REFERENCE: u32 = 40;

pub fn caption_size_at(frac: f32) -> u32 {
    let span = (CAPTION_SIZE_MAX - CAPTION_SIZE_MIN) as f32;
    CAPTION_SIZE_MIN + (frac.clamp(0.0, 1.0) * span).round() as u32
}

pub fn caption_size_frac(size: u32) -> f32 {
    let size = size.clamp(CAPTION_SIZE_MIN, CAPTION_SIZE_MAX);
    (size - CAPTION_SIZE_MIN) as f32 / (CAPTION_SIZE_MAX - CAPTION_SIZE_MIN) as f32
}

pub fn caption_size_percent(size: u32) -> u32 {
    let size = size.clamp(CAPTION_SIZE_MIN, CAPTION_SIZE_MAX);
    (size as f32 * 100.0 / CAPTION_SIZE_REFERENCE as f32).round() as u32
}

pub const CAPTION_COLORS: &[(u32, &str)] = &[
    (0xFFFFFF, "White"),
    (0xFFFF00, "Yellow"),
    (0x00FF00, "Green"),
    (0x00FFFF, "Cyan"),
    (0x0000FF, "Blue"),
    (0xFF00FF, "Magenta"),
    (0xFF0000, "Red"),
    (0x000000, "Black"),
];
pub const CAPTION_OPACITIES: &[(u32, &str)] =
    &[(25, "25%"), (50, "50%"), (75, "75%"), (100, "100%")];
pub const CAPTION_EDGES: &[(&str, &str)] = &[
    ("outline-shadow", "Outline and shadow"),
    ("outline", "Outline"),
    ("shadow", "Drop shadow"),
    ("none", "None"),
];
pub const CAPTION_ALIGNS: &[(&str, &str)] =
    &[("left", "Left"), ("center", "Center"), ("right", "Right")];

pub fn caption_align_at(frac: f32) -> &'static str {
    let frac = frac.clamp(0.0, 1.0);
    if frac < 1.0 / 3.0 {
        "left"
    } else if frac > 2.0 / 3.0 {
        "right"
    } else {
        "center"
    }
}

pub fn caption_align_frac(key: &str) -> f32 {
    match key {
        "left" => 0.0,
        "right" => 1.0,
        _ => 0.5,
    }
}

pub fn caption_align_x(key: &str) -> (&'static str, Option<u32>) {
    match key {
        "left" => ("left", Some(CAPTION_SIDE_MARGIN)),
        "right" => ("right", Some(CAPTION_SIDE_MARGIN)),
        _ => ("center", None),
    }
}

pub fn caption_font(key: &str) -> &'static str {
    if cfg!(windows) {
        match key {
            "serif" => "Georgia",
            "mono" => "Consolas",
            "casual" => "Comic Sans MS",
            _ => "Segoe UI",
        }
    } else {
        match key {
            "serif" => "DejaVu Serif",
            "mono" => "DejaVu Sans Mono",
            "casual" => "Comic Neue",
            _ => "DejaVu Sans",
        }
    }
}

/// 0xRRGGBB plus an opacity in percent, as mpv's "#AARRGGBB".
pub fn mpv_color(rgb: u32, opacity: u32) -> String {
    let a = (opacity.min(100) * 255 + 50) / 100;
    format!("#{a:02X}{:06X}", rgb & 0xFFFFFF)
}

pub fn mpv_media_title_option(title: &str) -> String {
    format!("force-media-title=%{}%{title}", title.len())
}

pub fn premature_eof(position: f64, duration: f64) -> bool {
    position.is_finite()
        && position >= 0.0
        && duration.is_finite()
        && duration > 0.0
        && duration - position > (duration * 0.02).clamp(1.0, 2.0)
}

pub fn quality_formats(info: &StreamInfo) -> &[StreamFormat] {
    if info.video.is_empty() {
        &info.muxed
    } else {
        &info.video
    }
}

pub fn quality_options(info: &StreamInfo) -> Vec<(u32, f64)> {
    let mut options: Vec<(u32, f64)> = Vec::new();
    for f in quality_formats(info).iter().filter(|f| f.height > 0) {
        let class = streams::fmt_class(f);
        match options.iter_mut().find(|(q, _)| *q == class) {
            Some((_, fps)) => *fps = fps.max(f.fps as f64),
            None => options.push((class, f.fps as f64)),
        }
    }
    options.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    options
}

pub fn rotation_for_video(current_id: Option<&str>, next_id: &str, rotation: u16) -> u16 {
    if current_id == Some(next_id) {
        rotation
    } else {
        0
    }
}

pub fn next_rotation(degrees: u16) -> u16 {
    match degrees % 360 {
        0 => 90,
        90 => 180,
        180 => 270,
        _ => 0,
    }
}

pub fn rotation_filter(degrees: u16) -> &'static str {
    match degrees % 360 {
        90 => "transpose=1",
        180 => "hflip,vflip",
        270 => "transpose=2",
        _ => "",
    }
}

pub fn clamp_seek(t: f64, duration: f64) -> f64 {
    if duration > 0.0 {
        t.clamp(0.0, (duration - 0.1).max(0.0))
    } else {
        t.max(0.0)
    }
}

pub const AB_MIN_LEN: f64 = 0.5;

pub fn clamp_ab_point(t: f64, duration: f64) -> f64 {
    if duration > 0.0 {
        t.clamp(0.0, duration)
    } else {
        t.max(0.0)
    }
}

pub fn ab_range(a: Option<f64>, b: Option<f64>) -> Option<(f64, f64)> {
    match (a, b) {
        (Some(a), Some(b)) if b - a >= AB_MIN_LEN => Some((a, b)),
        _ => None,
    }
}

pub fn chapter_target(starts: &[f64], now: f64, dir: i32) -> Option<f64> {
    let now = now + 0.01;
    if dir > 0 {
        return starts.iter().copied().find(|&s| s > now);
    }
    let cur = starts.iter().rposition(|&s| s <= now)?;
    Some(starts[cur.saturating_sub(1)])
}

pub fn extend_queue(
    queue: &mut Vec<VideoItem>,
    pos: Option<usize>,
    incoming: Vec<VideoItem>,
    shuffle: bool,
    rng: &mut impl rand::Rng,
) -> usize {
    let added = crate::core::api::innertube::append_unique_videos(queue, incoming);
    if added > 0 && shuffle {
        use rand::seq::SliceRandom;
        let after = pos.map_or(0, |i| i + 1).min(queue.len());
        queue[after..].shuffle(rng);
    }
    added
}

pub fn retain_unwatched(
    queue: &mut Vec<VideoItem>,
    pos: Option<usize>,
    watched: &HashSet<String>,
) -> Option<usize> {
    let current = pos.and_then(|i| queue.get(i)).map(|v| v.id.clone());
    queue.retain(|v| current.as_deref() == Some(v.id.as_str()) || !watched.contains(&v.id));
    current.and_then(|id| queue.iter().position(|v| v.id == id))
}

pub fn shuffle_queue_items(
    queue: &mut [VideoItem],
    pos: Option<usize>,
    rng: &mut impl rand::Rng,
) -> Option<usize> {
    use rand::seq::SliceRandom;
    if queue.is_empty() {
        return None;
    }
    if let Some(i) = pos.filter(|&i| i < queue.len()) {
        queue.swap(0, i);
        queue[1..].shuffle(rng);
        Some(0)
    } else {
        queue.shuffle(rng);
        None
    }
}

pub fn prune_skipped_segments(
    skipped: &mut HashSet<String>,
    segments: &[Segment],
    target: f64,
    keep_uuid: Option<&str>,
) {
    if target <= 0.5 && keep_uuid.is_none() {
        skipped.clear();
        return;
    }
    skipped.retain(|uuid| {
        if keep_uuid == Some(uuid.as_str()) {
            return true;
        }
        segments
            .iter()
            .find(|seg| &seg.uuid == uuid)
            .is_none_or(|seg| seg.end <= target + 0.5)
    });
}

pub fn start_position_for_play(
    is_live: bool,
    explicit_start: Option<f64>,
    resume_playback: bool,
    saved: impl FnOnce() -> Option<f64>,
) -> Option<f64> {
    if is_live {
        None
    } else {
        explicit_start.or_else(|| resume_playback.then(saved).flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn average_color_samples_bgra_frame_to_rgb() {
        // Solid BGRA pixel (B=20, G=100, R=200, A=255)
        let mut frame = vec![0u8; 16 * 12 * 4];
        for px in frame.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[20, 100, 200, 255]);
        }
        let rgb = average_color(&frame, 16, 12).unwrap();
        assert_eq!(rgb, Rgb::new(250, 125, 25));
        assert_eq!(average_color(&frame, 2, 2), None);
    }

    #[test]
    fn builds_the_filter_chain_for_every_combination() {
        assert_eq!(audio_filter("flat", false, Some(7.5)), "");
        assert_eq!(audio_filter("flat", true, Some(7.5)), "volume=-7.50dB");
        assert_eq!(audio_filter("bass", false, Some(7.5)), eq_filter("bass"));
        assert_eq!(
            audio_filter("bass", true, Some(7.5)),
            format!("{},volume=-7.50dB", eq_filter("bass"))
        );
        assert_eq!(audio_filter("unknown", true, Some(7.5)), "volume=-7.50dB");
    }

    #[test]
    fn only_loud_tracks_are_turned_down() {
        assert_eq!(audio_filter("flat", true, None), "");
        assert_eq!(audio_filter("flat", true, Some(-3.0)), "");
        assert_eq!(audio_filter("flat", true, Some(0.0)), "");
        assert_eq!(audio_filter("flat", true, Some(f64::NAN)), "");
        assert_eq!(audio_filter("flat", true, Some(40.0)), "volume=-24.00dB");
    }

    #[test]
    fn normalization_is_off_for_new_and_existing_settings() {
        assert!(!crate::core::store::Settings::default().normalize_volume);
        let old: crate::core::store::Settings = serde_json::from_str(r#"{"theme":"light"}"#).unwrap();
        assert!(!old.normalize_volume);
    }

    fn fmt(height: u32, fps: u32) -> StreamFormat {
        StreamFormat {
            height,
            width: height * 16 / 9,
            fps,
            ..Default::default()
        }
    }

    #[test]
    fn adaptive_formats_fill_the_menu_and_win_over_muxed() {
        let info = StreamInfo {
            video: vec![fmt(1080, 60), fmt(720, 30), fmt(1080, 30)],
            muxed: vec![fmt(360, 30)],
            ..Default::default()
        };
        assert_eq!(quality_formats(&info).len(), 3);
        assert_eq!(quality_formats(&info)[0].height, 1080);
        assert_eq!(quality_options(&info), vec![(1080, 60.0), (720, 30.0)]);
    }

    #[test]
    fn muxed_formats_fill_the_menu_without_adaptive_video() {
        let info = StreamInfo {
            muxed: vec![fmt(720, 30), fmt(1080, 60), fmt(1080, 30)],
            ..Default::default()
        };
        assert_eq!(quality_formats(&info).len(), 3);
        assert_eq!(quality_formats(&info)[0].height, 720);
        assert_eq!(quality_options(&info), vec![(1080, 60.0), (720, 30.0)]);
    }

    #[test]
    fn an_empty_response_offers_nothing() {
        assert!(quality_options(&StreamInfo::default()).is_empty());
    }

    #[test]
    fn clamps_ab_points_and_validates_range() {
        assert_eq!(clamp_ab_point(-1.0, 60.0), 0.0);
        assert_eq!(clamp_ab_point(75.0, 60.0), 60.0);
        assert_eq!(clamp_ab_point(12.0, 0.0), 12.0);
        assert_eq!(ab_range(None, Some(4.0)), None);
        assert_eq!(ab_range(Some(2.0), Some(2.2)), None);
        assert_eq!(ab_range(Some(2.0), Some(2.5)), Some((2.0, 2.5)));
    }

    #[test]
    fn rotation_helpers_cycle_and_map_to_mpv_filters() {
        assert_eq!(rotation_for_video(Some("a"), "a", 270), 270);
        assert_eq!(rotation_for_video(Some("a"), "b", 270), 0);
        assert_eq!(next_rotation(0), 90);
        assert_eq!(next_rotation(90), 180);
        assert_eq!(next_rotation(180), 270);
        assert_eq!(next_rotation(270), 0);
        assert_eq!(rotation_filter(0), "");
        assert_eq!(rotation_filter(90), "transpose=1");
        assert_eq!(rotation_filter(180), "hflip,vflip");
        assert_eq!(rotation_filter(270), "transpose=2");
    }

    #[test]
    fn distinguishes_truncated_playback_from_a_normal_end() {
        assert!(premature_eof(3.76, 12.0));
        assert!(!premature_eof(11.96, 12.0));
        assert!(!premature_eof(0.0, 0.0));
        assert!(!premature_eof(0.0, 0.3));
    }

    #[test]
    fn quotes_title_using_utf8_byte_length() {
        assert_eq!(
            mpv_media_title_option("[É], 日本語"),
            "force-media-title=%15%[É], 日本語"
        );
    }

    #[test]
    fn mpv_accepts_engine_and_loadfile_options() {
        if !super::super::mpv::available() {
            return;
        }
        let engine_opts: &[(&str, &str)] = &[
            ("vo", "null"),
            ("ao", "null"),
            ("vid", "auto"),
            ("keep-open", "yes"),
            ("idle", "yes"),
            ("ytdl", "no"),
            ("terminal", "no"),
            ("cache", "yes"),
            ("demuxer-lavf-o", "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5"),
            ("stream-lavf-o", "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,reconnect_delay_max=5"),
            ("audio-device", "auto"),
            ("audio-fallback-to-null", "yes"),
            ("audio-pitch-correction", "yes"),
            ("video-rotate", "no"),
            ("framedrop", "decoder+vo"),
        ];
        let mpv = super::super::mpv::Mpv::new(engine_opts, |_| {}).expect("mpv init");
        let load_opts = [
            "speed=1".to_string(),
            "demuxer-lavf-analyzeduration=0.8".to_string(),
            "cache-secs=40".to_string(),
            "pause=yes".to_string(),
            mpv_media_title_option("Test, video, with, commas"),
        ]
        .join(",");
        let res = mpv
            .command_sync(&["loadfile", "null://", "replace", "-1", &load_opts])
            .or_else(|_| mpv.command_sync(&["loadfile", "null://", "replace", &load_opts]));
        assert!(res.is_ok(), "loadfile rejected options: {res:?}");
    }

    #[test]
    fn caption_colors_and_language_selection() {
        assert_eq!(mpv_color(0xFFFF00, 100), "#FFFFFF00");
        assert_eq!(mpv_color(0x000000, 75), "#BF000000");
        assert_eq!(mpv_color(0x123456, 0), "#00123456");

        let info = StreamInfo {
            original_language: Some("ja".into()),
            captions: vec![
                CaptionTrack { lang: "en".into(), name: "English".into(), auto: false, ..Default::default() },
                CaptionTrack { lang: "ja".into(), name: "Japanese (auto-generated)".into(), auto: true, ..Default::default() },
                CaptionTrack { lang: "ja".into(), name: "Japanese".into(), auto: false, ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(pick_caption(&info, "original"), Some(2));

        let tr_info = StreamInfo {
            title: "Ev Genci Nedir? Gençler Neden Çalışmıyor?".into(),
            description: "Bu bölümde yeni neslin sorunlarını konuşuyoruz. https://instagram.com/test".into(),
            captions: vec![
                CaptionTrack { lang: "en".into(), name: "English (auto-generated)".into(), auto: true, ..Default::default() },
                CaptionTrack { lang: "tr".into(), name: "Turkish".into(), auto: false, ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(pick_caption(&tr_info, "original"), Some(1));
    }

    #[test]
    fn chapter_jumps_and_seek_clamping() {
        let c = [0.0, 60.0, 120.0];
        assert_eq!(chapter_target(&c, 30.0, 1), Some(60.0));
        assert_eq!(chapter_target(&c, 60.0, 1), Some(120.0));
        assert_eq!(chapter_target(&c, 130.0, 1), None);
        assert_eq!(chapter_target(&c, 90.0, -1), Some(0.0));
        assert_eq!(clamp_seek(30.0, 120.0), 30.0);
        assert_eq!(clamp_seek(120.0, 120.0), 119.9);
        assert_eq!(clamp_seek(-1.0, 120.0), 0.0);
        assert_eq!(clamp_seek(0.05, 0.05), 0.0);
    }

    #[test]
    fn queue_unwatched_extend_shuffle_and_sponsorblock_prune() {
        let vids = |ids: &[&str]| -> Vec<VideoItem> {
            ids.iter().map(|id| VideoItem { id: (*id).into(), ..Default::default() }).collect()
        };
        let watched = |ids: &[&str]| -> HashSet<String> {
            ids.iter().map(|id| (*id).into()).collect()
        };

        let mut q = vids(&["a", "b", "c", "d"]);
        assert_eq!(retain_unwatched(&mut q, Some(2), &watched(&["a", "c"])), Some(1));
        assert_eq!(q.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["b", "c", "d"]);

        let mut q2: Vec<VideoItem> = (0..10).map(|i| VideoItem { id: format!("v{i}"), ..Default::default() }).collect();
        let mut rng = rand::rng();
        assert_eq!(shuffle_queue_items(&mut q2, Some(6), &mut rng), Some(0));
        assert_eq!(q2[0].id, "v6");

        let added = extend_queue(&mut q2, Some(0), vids(&["v6", "v10", "v11"]), true, &mut rng);
        assert_eq!(added, 2);
        assert_eq!(q2.len(), 12);

        let segs = vec![
            Segment { uuid: "s1".into(), start: 10.0, end: 25.0, category: "sponsor".into(), action: "skip".into() },
            Segment { uuid: "s2".into(), start: 60.0, end: 90.0, category: "sponsor".into(), action: "skip".into() },
        ];
        let mut skipped: HashSet<String> = ["s1", "s2"].into_iter().map(str::to_string).collect();
        prune_skipped_segments(&mut skipped, &segs, 40.0, None);
        assert!(skipped.contains("s1") && !skipped.contains("s2"));
    }

    #[test]
    fn caption_size_and_align_round_trips() {
        for size in CAPTION_SIZE_MIN..=CAPTION_SIZE_MAX {
            assert_eq!(caption_size_at(caption_size_frac(size)), size);
        }
        assert_eq!(caption_size_percent(40), 100);
        assert_eq!(caption_align_x("left"), ("left", Some(CAPTION_SIDE_MARGIN)));
        assert_eq!(caption_align_x("center"), ("center", None));
        for &(key, _) in CAPTION_ALIGNS {
            assert_eq!(caption_align_at(caption_align_frac(key)), key);
        }
    }

    #[test]
    fn live_streams_ignore_saved_resume_position() {
        assert_eq!(start_position_for_play(true, None, true, || Some(1800.0)), None);
        assert_eq!(start_position_for_play(false, None, true, || Some(345.0)), Some(345.0));
        assert_eq!(start_position_for_play(false, Some(60.0), true, || Some(345.0)), Some(60.0));
    }
}

