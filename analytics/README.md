# Barlets analytics

Two independent Rust Workers share a Cloudflare D1 database. The Windows application builds separately and never needs a cloud account or an API token.

| Component | Purpose | Access |
| --- | --- | --- |
| Collector | Accept a bounded daily summary at `POST /v1/daily` | Public, write only |
| Dashboard | Show 7, 30 or 90 days of totals and public GitHub package downloads | Cloudflare Access and a single owner email |
| Browser helper | Retrieve public counters if the shared edge address is throttled | Loaded by the signed-in dashboard only when needed |

The handler checks the identity supplied by [Cloudflare Access](https://developers.cloudflare.com/workers/configuration/cloudflare-access/) before opening D1, serving browser code or calling GitHub. Missing identity, missing owner configuration and unrelated accounts get a denial. No client-supplied identity headers are used.

## Build and test

Use Rust stable with the `wasm32-unknown-unknown` target, `worker-build` 0.10.0, `wasm-bindgen-cli` 0.2.131, Wrangler 4 and PowerShell. Commands below run from the project root.

```powershell
rustup target add wasm32-unknown-unknown --toolchain stable
cargo +stable install worker-build --version 0.10.0 --locked
cargo +stable install wasm-bindgen-cli --version 0.2.131 --bin wasm-bindgen --locked
cargo +stable test --manifest-path analytics/Cargo.toml --locked
pwsh -File ./analytics/build.ps1
```

The build produces a small Rust browser module and its generated bindings before building the two Workers. It checks all three outputs for local source paths. SQLite is a test-only dependency for replaying the D1 queries on the host.

## Set up an account

1. Choose a neutral [workers.dev subdomain](https://developers.cloudflare.com/workers/configuration/routing/workers-dev/) before distributing a client. Its name is shared across the account. Create a D1 database with `wrangler d1 create barlets-stats --jurisdiction eu` and keep its ID locally.
2. Run `pwsh -File ./analytics/build.ps1 -DatabaseId <database-uuid>`. The two ignored `wrangler.local.*.json` files carry the database ID. Use an unused numeric `-RateLimitNamespace` if the account already uses 1001. The default routes are `stats.<subdomain>.workers.dev` and `events.<subdomain>.workers.dev`. The database name can stay the same if a Worker is renamed.
3. Apply the migrations locally with `wrangler d1 migrations apply barlets-stats --local --config analytics/wrangler.local.panel.json`. Use a separate local configuration with Wrangler's simulated Access identity and a matching test owner for development. Never deploy a simulated identity.
4. Apply the same migrations with `--remote` for the intended database. Deploy the panel with `wrangler deploy --config analytics/wrangler.local.panel.json`. Without an owner it denies every request.
5. In Workers & Pages open the panel's **Security** or **Access** tab. Enable Cloudflare Access for **All traffic** with the account-members policy or a narrower owner policy. Keep preview URLs off. Configure the exact approved email via `wrangler secret put OWNER_EMAIL --config analytics/wrangler.local.panel.json`. Keep that value out of source control and out of the Windows build.
6. Verify a fresh anonymous request redirects to Access, an unrelated identity is rejected and the owner can load all three periods. Deploy the collector separately with `wrangler deploy --config analytics/wrangler.local.collector.json`. Verify malformed input receives an error and creates no rows. Use a disposable local database for valid synthetic reports.
7. Project packages use `events.barlets.workers.dev`. Set `BARLETS_USAGE_HOST` to your own collector hostname before building a fork or set it to `off` to build without the feature. Run `pwsh -File ./tools/package.ps1`. Add supported client versions to `versions.txt` and update the collector before distributing them.

## Installer and client

The interactive wizard shows **Privacy** and a single checkbox. The box defaults to checked on a new installation. Repair shows the saved value. A silent update never creates permission. The portable ZIP has no journal and its launcher cannot enable reporting.

The installer stages `usage-v1.json` in the candidate version directory only when enabled. The file is capped at 4 KiB. It contains the approved hostname and a bounded queue. Updates copy the queue only for the same destination after the previous instance stops. The app checks the committed version and slot again before sending. A failed trial preserves the previous choice. On success setup retires the old queue. General settings never carry permission.

The first summary is due after one minute or at midnight UTC, whichever comes first. If counts change after that, the client can send one revision after midnight. Retries reuse the same random 128-bit code for that day. Launch counts saturate at 255. D1 accepts the last seven UTC days and removes expired daily rows in batches on successful submissions. Cleanup can lag if traffic stops. The aggregate tables have no daily identifiers.

## Interpreting the numbers

- **Reporting** counts participating profiles that ran during a UTC day, including an idle app. **Active** means an interaction was recorded. **First reports** count newly participating profiles. A reinstall or re-enabling reports can count again. No identifier joins different days.
- The daily summaries are provisional until the next UTC day. Missing reports appear as gaps. Averages cover days with data. Module, package and version totals count profile-days. A single profile can contribute to multiple modules.
- The [GitHub Releases API](https://docs.github.com/en/rest/releases/releases#list-releases) supplies lifetime counts for the installer and portable ZIP. Manifests and checksums are ignored. The panel caches the public counts for ten minutes and respects rate limits. If the Worker cannot refresh, the owner's browser tries the same public endpoint without credentials or referrer. It can cache public results in the current tab. The last database snapshot stays visible with its date when both sources fail.
- The collector enforces the schema, a 320-byte maximum, a version list and a [rate limit](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/) of 20 requests per minute per source at each edge location. Limits are approximate. Anonymous reports are self-reported estimates. They cannot establish unique people or prove that a sender ran a genuine binary.
- The hot database path uses a deduplicating upsert, a trigger for aggregate deltas and bounded cleanup. No cron job, analytics SDK, resident client process or additional server is required. Review [D1 quotas](https://developers.cloudflare.com/d1/platform/pricing/) as traffic grows.

[User-facing privacy details](../docs/privacy.md)
