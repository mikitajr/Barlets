//! Standalone Cloudflare Workers. The collector contains no dashboard or read route.
#[cfg(all(target_arch = "wasm32", feature = "browser"))]
mod browser;
#[cfg(any(
    test,
    all(target_arch = "wasm32", any(feature = "panel", feature = "browser"))
))]
pub mod dashboard;
#[cfg(any(test, all(target_arch = "wasm32", feature = "collector")))]
mod protocol;
#[cfg(any(
    test,
    all(target_arch = "wasm32", any(feature = "panel", feature = "browser"))
))]
pub mod summary;

#[cfg(all(target_arch = "wasm32", feature = "collector"))]
mod collector;
#[cfg(all(target_arch = "wasm32", feature = "panel"))]
mod panel;

#[cfg(all(target_arch = "wasm32", any(feature = "panel", feature = "collector")))]
use worker::{Context, Env, Request, Response, Result, event};

#[cfg(all(
    target_arch = "wasm32",
    any(
        all(feature = "collector", feature = "panel"),
        all(feature = "browser", any(feature = "panel", feature = "collector"))
    )
))]
compile_error!("Build the private panel and public collector separately");

#[cfg(all(target_arch = "wasm32", any(feature = "panel", feature = "collector")))]
#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    #[cfg(feature = "collector")]
    let result = collector::handle(req, env).await;
    #[cfg(feature = "panel")]
    let result = panel::handle(req, env, _ctx).await;

    // Never reflect API responses, exceptions or raw input in error text.
    let mut response = match result {
        Ok(response) => response,
        Err(_) => Response::error("Temporarily unavailable", 503)?,
    };
    let headers = response.headers_mut();
    headers.set("Cache-Control", "private, no-store")?;
    headers.set("X-Content-Type-Options", "nosniff")?;
    headers.set("Referrer-Policy", "no-referrer")?;
    if !headers.has("Content-Security-Policy")? {
        headers.set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")?;
    }
    Ok(response)
}
