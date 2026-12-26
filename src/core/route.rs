//! Pure-Rust navigation routes and YouTube / `streamtube:` link parsing.
use crate::core::api::{http, innertube};
use crate::core::i18n::t;
use crate::core::links;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Route {
    Home,
    Explore(usize),
    Shorts(Option<String>),
    Subscriptions,
    Channels,
    History,
    Library,
    LocalPlaylist(i64),
    Playlist(String),
    Search(String),
    Channel(String),
    Watch {
        id: String,
        playlist: Option<String>,
        start: Option<f64>,
    },
    Settings,
    Downloads,
    Offline,
}

impl Route {
    pub fn title(&self) -> String {
        match self {
            Route::Home => t("Home").into(),
            Route::Explore(i) => innertube::EXPLORE
                .get(*i)
                .map(|e| t(e.0).to_string())
                .unwrap_or_default(),
            Route::Shorts(_) => "Shorts".into(),
            Route::Subscriptions => t("Subscriptions").into(),
            Route::Channels => t("Channels").into(),
            Route::History => t("History").into(),
            Route::Library => t("Playlists").into(),
            Route::LocalPlaylist(_) | Route::Playlist(_) => t("Playlist").into(),
            Route::Search(q) => q.clone(),
            Route::Channel(_) => t("Channel").into(),
            Route::Watch { .. } => t("Watch").into(),
            Route::Settings => t("Settings").into(),
            Route::Downloads => t("Downloads").into(),
            Route::Offline => t("Offline videos").into(),
        }
    }
}

/// The page a YouTube (or `streamtube:`) link opens, if it's one we understand.
pub fn route_from_link(arg: &str) -> Option<Route> {
    let arg = links::normalize(arg);
    let search_arg = arg
        .contains("/results?")
        .then(|| {
            arg.split(['?', '&'])
                .find_map(|kv| kv.strip_prefix("search_query="))
        })
        .flatten()
        .map(|q| http::urldecode(&q.replace('+', " ")))
        .filter(|q| !q.trim().is_empty());
    let param = |key: &str| {
        arg.split(['?', '&', '#'])
            .skip(1)
            .find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
            .map(str::to_string)
    };
    search_arg.map(Route::Search).or_else(|| {
        innertube::parse_youtube_url(&arg).map(|r| match r {
            innertube::ResolvedUrl::Video(id) => Route::Watch {
                id,
                playlist: param("list").filter(|l| !l.is_empty()),
                start: param("t")
                    .or_else(|| param("start"))
                    .and_then(|t| parse_link_time(&t))
                    .filter(|t| *t > 0.0),
            },
            innertube::ResolvedUrl::Channel(id) => Route::Channel(id),
            innertube::ResolvedUrl::Playlist(id) => Route::Playlist(id),
        })
    })
}

/// Parses `"90"`, `"90s"`, `"1m30s"` or `"1h2m3s"` into seconds.
pub fn parse_link_time(t: &str) -> Option<f64> {
    if let Ok(s) = t.trim_end_matches('s').parse::<f64>() {
        return Some(s);
    }
    let (mut total, mut num) = (0.0, String::new());
    for c in t.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            total += n * match c {
                'h' => 3600.0,
                'm' => 60.0,
                's' => 1.0,
                _ => return None,
            };
        }
    }
    num.is_empty().then_some(total)
}

#[cfg(test)]
mod tests {
    use super::{Route, parse_link_time, route_from_link};

    #[test]
    fn links_keep_time_and_playlist() {
        let r = route_from_link(
            "streamtube://open?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ%26t%3D1m30s%26list%3DPL123",
        );
        assert!(
            matches!(
                r,
                Some(Route::Watch {
                    ref id,
                    playlist: Some(ref l),
                    start: Some(s)
                }) if id == "dQw4w9WgXcQ" && l == "PL123" && s == 90.0
            ),
            "{r:?}"
        );
        let r = route_from_link("https://youtu.be/dQw4w9WgXcQ?t=42");
        assert!(
            matches!(r, Some(Route::Watch { start: Some(s), playlist: None, .. }) if s == 42.0),
            "{r:?}"
        );
        let r = route_from_link("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert!(matches!(r, Some(Route::Watch { start: None, playlist: None, .. })), "{r:?}");
        assert_eq!(parse_link_time("1h2m3s"), Some(3723.0));
        assert_eq!(parse_link_time("abc"), None);
    }
}

