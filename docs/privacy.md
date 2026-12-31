# Usage statistics

In Barlets 0.1.4, **Send usage statistics** is checked on a fresh install. Clear it under **Privacy** in setup to install without reporting. To change your choice later, reopen the installer and complete the repair. Updates keep the existing choice. Older installations without a choice, portable copies and standalone builds do not start reporting automatically.

A daily summary includes the UTC date, version, package, launch count, first participation and which features were used. A random code changes daily and lets the service ignore duplicate reports. Barlets excludes names, device IDs, files, links, media titles, audio, accounts and AI quota values.

The project receives summaries over HTTPS through Cloudflare. Cloudflare sees the connection IP address for rate limiting. Barlets does not save it in the reporting database. Pending reports cover up to seven days. Turning reporting off discards the pending queue. Previously sent totals remain in the statistics.

The preview keeps verified [profile addresses](providers.md#profiles-on-this-computer) on the computer and excludes them from usage reports.

GitHub counts downloads of public release files separately, including repeat downloads and updates.

[Back to Barlets](../README.md)
