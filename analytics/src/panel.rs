//! Everything, including the GitHub request, runs behind the owner check.
use super::{
    dashboard::{self, Data, DownloadError, Release},
    summary::{aggregate, github_page, owner_matches},
};
use js_sys::{Function, Promise, Reflect};
use serde::Deserialize;
use worker::{
    AbortSignal, Context, D1Database, Env, Fetch, Method, Request, Response, Result,
    wasm_bindgen::{JsCast, JsValue},
    wasm_bindgen_futures::JsFuture,
};

/// Access builds this context after sign-in. Never authorize from a client
/// header. Keep the WASM interop here until the SDK exposes ctx.access.
async fn identity(ctx: &Context) -> Option<String> {
    let context: &JsValue = ctx.as_ref().as_ref();
    let access = Reflect::get(context, &"access".into()).ok()?;
    if !access.is_object() {
        return None;
    }
    let get = Reflect::get(&access, &"getIdentity".into())
        .ok()?
        .dyn_into::<Function>()
        .ok()?;
    let result = JsFuture::from(Promise::resolve(&get.call0(&access).ok()?))
        .await
        .ok()?;
    Reflect::get(&result, &"email".into()).ok()?.as_string()
}

pub async fn handle(req: Request, env: Env, ctx: Context) -> Result<Response> {
    let owner = env.secret("OWNER_EMAIL").ok().map(|s| s.to_string());
    if !owner_matches(identity(&ctx).await.as_deref(), owner.as_deref()) {
        return Response::error("Access required", 403);
    }
    let path = req.path();
    if !matches!(path.as_str(), "/" | "/counts.js" | "/counts_bg.wasm") {
        return Response::error("Not found", 404);
    }
    if req.method() != Method::Get {
        return Response::error("Method not allowed", 405);
    }
    if path != "/" {
        // Only the generated ES module needs a one-line wasm-bindgen bootstrap.
        let (body, mime) = if path == "/counts.js" {
            (
                concat!(
                    include_str!("../build-browser/counts.js"),
                    "\nawait __wbg_init();\n"
                )
                .as_bytes(),
                "text/javascript; charset=utf-8",
            )
        } else {
            (
                include_bytes!("../build-browser/counts_bg.wasm").as_slice(),
                "application/wasm",
            )
        };
        let mut asset = Response::from_bytes(body.to_vec())?;
        asset.headers_mut().set("Content-Type", mime)?;
        asset
            .headers_mut()
            .set("Cross-Origin-Resource-Policy", "same-origin")?;
        return Ok(asset);
    }
    let days = req
        .url()?
        .query_pairs()
        .find(|(k, _)| k == "days")
        .map_or(30, |(_, n)| match n.as_ref() {
            "7" => 7,
            "90" => 90,
            _ => 30,
        });
    let now = (js_sys::Date::now() / 1000.) as i64;
    let today = now.div_euclid(86400);
    let db = env.d1("DB")?;
    let rows = db
        .prepare("SELECT * FROM totals WHERE day BETWEEN ?1 AND ?2 ORDER BY day")
        .bind(&[
            ((today - i64::from(days) + 1) as f64).into(),
            (today as f64).into(),
        ])?
        .all()
        .await?
        .results()?;
    let mut data = aggregate(today, days, rows);
    downloads(&db, &mut data, now).await;
    let mut html = Response::from_html(dashboard::render(&data))?;
    if data.downloads_error.is_some() {
        html.headers_mut().set("Content-Security-Policy", "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https://api.github.com; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")?;
    }
    Ok(html)
}

#[derive(Deserialize)]
struct Snapshot {
    updated_at: i64,
    counts: String,
}

async fn downloads(db: &D1Database, data: &mut Data, now: i64) {
    // Share a previous snapshot across edge locations. A GitHub outage or
    // throttled IP must not hide activity or reset lifetime counters to zero.
    let last = db
        .prepare("SELECT updated_at, counts FROM downloads WHERE singleton=1")
        .first::<Snapshot>(None)
        .await
        .ok()
        .flatten();
    if let Some(last) = last
        && let Ok(releases) = serde_json::from_str::<Vec<Release>>(&last.counts)
    {
        data.downloads_at = Some(last.updated_at);
        data.releases = Some(releases);
        if (0..600).contains(&(now - last.updated_at)) {
            return;
        }
    }
    let until = db
        .prepare("SELECT retry_at FROM github_retry WHERE singleton=1")
        .first::<i64>(Some("retry_at"))
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    if until > now {
        data.downloads_stale = data.releases.is_some();
        data.downloads_error = Some(DownloadError::RateLimit);
        return;
    }
    let releases = match fetch_releases(db, now).await {
        Ok(releases) => releases,
        Err(issue) => {
            data.downloads_stale = data.releases.is_some();
            data.downloads_error = Some(issue);
            return;
        }
    };
    if let Ok(counts)=serde_json::to_string(&releases)
        && counts.len()<=131_072
        && let Ok(statement)=db.prepare(
            "INSERT INTO downloads(singleton,updated_at,counts) VALUES (1,?1,?2)
             ON CONFLICT(singleton) DO UPDATE SET updated_at=excluded.updated_at, counts=excluded.counts
             WHERE excluded.updated_at>downloads.updated_at"
        ).bind(&[(now as f64).into(),counts.into()])
    {
        let _=statement.run().await;
    }
    data.releases = Some(releases);
    data.downloads_at = Some(now);
}

async fn fetch_releases(
    db: &D1Database,
    now: i64,
) -> std::result::Result<Vec<Release>, DownloadError> {
    use DownloadError::{Network, Unexpected};
    let signal = AbortSignal::from(worker::web_sys::AbortSignal::timeout_with_u32(4000));
    let mut all = Vec::new();
    for page in 1..=12 {
        let url = format!(
            "https://api.github.com/repos/mikitajr/Barlets/releases?per_page=100&page={page}"
        );
        let mut req = Request::new(&url, Method::Get).map_err(|_| Network)?;
        let headers = req.headers_mut().map_err(|_| Network)?;
        headers
            .set("User-Agent", "Barlets-Stats")
            .map_err(|_| Network)?;
        headers
            .set("Accept", "application/vnd.github+json")
            .map_err(|_| Network)?;
        let mut res = Fetch::Request(req)
            .send_with_signal(&signal)
            .await
            .map_err(|_| Network)?;
        if res.status_code() != 200 {
            let exhausted = res
                .headers()
                .get("X-RateLimit-Remaining")
                .ok()
                .flatten()
                .as_deref()
                == Some("0");
            if exhausted || res.status_code() == 429 {
                let read_number = |name: &str| {
                    res.headers()
                        .get(name)
                        .ok()
                        .flatten()
                        .and_then(|v| v.parse::<i64>().ok())
                };
                let reset = read_number("X-RateLimit-Reset").unwrap_or(now + 600);
                let wait = read_number("Retry-After").unwrap_or(60);
                let until = reset.max(now.saturating_add(wait.max(60)));
                if let Ok(stmt)=db.prepare("INSERT INTO github_retry(singleton,retry_at) VALUES (1,?1)
                    ON CONFLICT(singleton) DO UPDATE SET retry_at=max(excluded.retry_at,github_retry.retry_at)")
                    .bind(&[(until as f64).into()]) {
                    let _=stmt.run().await;
                }
                return Err(DownloadError::RateLimit);
            }
            return Err(DownloadError::Http(res.status_code()));
        }
        let more = res
            .headers()
            .get("Link")
            .map_err(|_| Unexpected)?
            .is_some_and(|s| s.contains("rel=\"next\""));
        all.extend(github_page(&res.bytes().await.map_err(|_| Network)?).ok_or(Unexpected)?);
        if !more {
            return Ok(all);
        }
    }
    Err(Unexpected) // Never label a partial page of counters as lifetime totals.
}
