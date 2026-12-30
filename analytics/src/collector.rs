//! One write-only endpoint. No query strings, browser clients or cross-origin reads.
use crate::protocol::{MAX_BYTES, RETAIN_DAYS, Report};
use futures_util::StreamExt;
use worker::{Env, Method, Request, Response, Result};

pub async fn handle(mut req: Request, env: Env) -> Result<Response> {
    if req.path() != "/v1/daily" || req.url()?.query().is_some() {
        return Response::error("Not found", 404);
    }
    if req.method() != Method::Post {
        return Response::error("Method not allowed", 405);
    }
    let h = req.headers();
    if h.has("Origin")?
        || h.has("Content-Encoding")?
        || !h
            .get("Content-Type")?
            .is_some_and(|s| s.eq_ignore_ascii_case("application/json"))
    {
        return Response::error("Unsupported request", 415);
    }
    if let Some(size) = h.get("Content-Length")?
        && !size
            .parse::<usize>()
            .is_ok_and(|n| (1..=MAX_BYTES).contains(&n))
    {
        return Response::error("Size limit", 413);
    }

    // Workers supplies the connection address. Use it only as a short-lived
    // counter key at this edge location. Neither D1 nor application logs see it.
    let source = h.get("CF-Connecting-IP")?.unwrap_or_default();
    if source.is_empty() || source.len() > 45 {
        return Response::error("Bad request", 400);
    }
    if !env.rate_limiter("LIMITER")?.limit(source).await?.success {
        return Response::error("Retry later", 429);
    }
    // An intermediary may reframe a small request without a Content-Length.
    let Ok(mut stream) = req.stream() else {
        return Response::error("Missing summary", 400);
    };
    let mut bytes = Vec::with_capacity(MAX_BYTES);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if chunk.len() > MAX_BYTES - bytes.len() {
            return Response::error("Size limit", 413);
        }
        bytes.extend(chunk);
    }
    let today = (js_sys::Date::now() as i64).div_euclid(86_400_000);
    let Some(row) = Report::parse(&bytes, today) else {
        return Response::error("Invalid summary", 400);
    };

    let db = env.d1("DB")?;
    let upsert = db.prepare(include_str!("../queries/report.sql")).bind(&[
        (row.day as f64).into(),
        row.id.into(),
        row.revision.into(),
        row.app_version.into(),
        row.distribution.into(),
        row.first_run.into(),
        row.starts.into(),
        row.modules.into(),
    ])?;
    let expire = db
        .prepare(include_str!("../queries/expire.sql"))
        .bind(&[((today - RETAIN_DAYS + 1) as f64).into()])?;
    if !db
        .batch(vec![upsert, expire])
        .await?
        .iter()
        .all(|r| r.success())
    {
        return Response::error("Retry later", 503);
    }
    Response::empty().map(|r| r.with_status(204))
}
