//! Fallback for anonymous GitHub API limits on a shared edge address.
//! Runs only in the authenticated dashboard. It reads public release counters
//! without credentials and never transmits page contents or the D1 aggregates.
use super::{
    dashboard::{self, Data, Release},
    summary::github_page,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AbortSignal, ReferrerPolicy, RequestCredentials, RequestInit, RequestMode, RequestRedirect,
    Response, Window,
};

const CACHE: &str = "barlets.github-counts.v1";
const RETRY: &str = "barlets.github-retry.v1";

#[derive(Deserialize, Serialize)]
struct PublicCounts {
    at: i64,
    releases: Vec<Release>,
}

#[wasm_bindgen(start)]
pub fn start() {
    spawn_local(async {
        let _ = refresh().await;
    });
}

async fn refresh() -> Option<()> {
    let win = web_sys::window()?;
    let card = win.document()?.get_element_by_id("github-counts")?;
    let now = (js_sys::Date::now() / 1000.) as i64;
    let storage = win.session_storage().ok().flatten();
    let get = |key| storage.as_ref()?.get_item(key).ok().flatten();
    let set = |key: &str, value: &str| {
        if let Some(store) = &storage {
            let _ = store.set_item(key, value);
        }
    };
    let previous = get(CACHE)
        .filter(|s| s.len() <= 131_072)
        .and_then(|s| serde_json::from_str::<PublicCounts>(&s).ok())
        .filter(|s| (0..600).contains(&(now - s.at)));
    let public = if let Some(cached) = previous {
        cached
    } else {
        let retry = get(RETRY)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or_default();
        if retry > now {
            return None;
        }
        set(RETRY, &(now + 300).to_string());
        let releases = match fetch(&win, now).await {
            Ok(items) => items,
            Err(until) => {
                set(RETRY, &until.to_string());
                return None;
            }
        };
        let fresh = PublicCounts { at: now, releases };
        if let Ok(text) = serde_json::to_string(&fresh)
            && text.len() <= 131_072
        {
            set(CACHE, &text);
        }
        fresh
    };
    let details = card
        .query_selector("details[open]")
        .ok()
        .flatten()
        .is_some();
    let mut html = String::new();
    dashboard::downloads(
        &mut html,
        &Data {
            downloads_at: Some(public.at),
            releases: Some(public.releases),
            ..Data::default()
        },
    );
    // The same server-side renderer escapes release tags and only formats
    // validated numeric counters. The remainder of the page stays untouched.
    card.set_outer_html(&html);
    if details
        && let Some(expanded) = win
            .document()?
            .query_selector("#github-counts details")
            .ok()
            .flatten()
    {
        let _ = expanded.set_attribute("open", "");
    }
    Some(())
}

async fn fetch(win: &Window, now: i64) -> Result<Vec<Release>, i64> {
    let wait = now + 300;
    let signal = AbortSignal::timeout_with_u32(5000);
    let options = RequestInit::new();
    options.set_mode(RequestMode::Cors);
    options.set_credentials(RequestCredentials::Omit);
    options.set_referrer_policy(ReferrerPolicy::NoReferrer);
    options.set_redirect(RequestRedirect::Error);
    options.set_signal(Some(&signal));
    let mut all = Vec::new();
    for page in 1..=12 {
        let url = format!(
            "https://api.github.com/repos/mikitajr/Barlets/releases?per_page=100&page={page}"
        );
        let reply = JsFuture::from(win.fetch_with_str_and_init(&url, &options))
            .await
            .map_err(|_| wait)?
            .dyn_into::<Response>()
            .map_err(|_| wait)?;
        let header = |name| reply.headers().get(name).ok().flatten();
        if reply.status() != 200 {
            let until = header("X-RateLimit-Reset")
                .and_then(|s| s.parse().ok())
                .unwrap_or(wait);
            let delay = header("Retry-After")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            return Err(until.max(wait).max(now.saturating_add(delay)));
        }
        let text = JsFuture::from(reply.text().map_err(|_| wait)?)
            .await
            .map_err(|_| wait)?
            .as_string()
            .ok_or(wait)?;
        all.extend(github_page(text.as_bytes()).ok_or(wait)?);
        if !header("Link").is_some_and(|s| s.contains("rel=\"next\"")) {
            return Ok(all);
        }
    }
    Err(wait)
}
