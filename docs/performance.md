[Barlets](../README.md) / Measurements

# What runs in the background

The resident Windows process uses Rust, Win32 child windows, DirectWrite for text and tiny-skia for vector drawing. It sleeps between messages. The artwork animation repaints the cover. Battery highlights reuse the existing pixels. Energy saving and Windows reduced motion disable decorative effects.

The player subscribes to media changes. The optional browser adapter runs only with the player and browser music enabled. The mixer uses Windows session events. Device reads and quota refreshes run outside the window callback. There is no resident browser engine or update service.

## Measured on Windows 11 x64

The idle target is a private working set at or below 7 MiB at the 95th percentile and average CPU below 0.1% of the machine. Total working set includes shared pages. Private commit includes private allocations that can be paged out.

The [measurement tool](../src/bin/measure.rs) samples after a four-second warm-up, then every five seconds. A ten-minute run contains 121 samples. Process CPU time is the sum of user and kernel time. CPU share divides that time by elapsed wall time and the number of logical processors. No working set trimming is performed.

| Build and activity | Duration | Private p95 | Total p95 | Commit p95 | CPU time | Machine CPU |
|:--|--:|--:|--:|--:|--:|--:|
| 0.1.3, live taskbar | 600 s | 6.89 MiB | 35.94 MiB | 9.32 MiB | 0.219 s | 0.0030% |
| 0.1.3, same process later | 600 s | 5.10 MiB | 34.06 MiB | 9.44 MiB | 0.188 s | 0.0026% |
| 0.1.2, live taskbar | 600 s | 6.02 MiB | 34.90 MiB | 8.02 MiB | 0.516 s | 0.0072% |

The two 0.1.3 runs used the same resident process on a PC with 12 logical processors and two 1080p displays at 100% scale. The controls were on the primary taskbar. Animation was enabled. The music filter selected Spotify. The browser adapter and mixer were off. Device connectivity, artwork, open windows and Windows memory management all affect the result.

## Playback on two screens

The `dual-play` scenario shows a simulated track, battery outlines and AI readings on both taskbars. In a separate 45-second measurement, p95 was 3.91 MiB private, 20.29 MiB total and 5.61 MiB committed. The process CPU counter did not advance between samples. The animation ran throughout, so this cannot establish zero CPU use. This scenario uses sample data and excludes live device queries and client commands.

## Optional browser adapter

A standalone Rust test measured the listener and a simulated local player. The test process used 0.66 MiB of private working set at p95 while listening and 0.85 MiB during simulated playback, including the test client. Each interval lasted 45 seconds. The 52 routine position updates triggered no additional player notifications. This test excludes the browser, extension and main Barlets window.

## Temporary work

Client commands have their own process costs. In earlier individual runs on this PC, Codex peaked at 20.36 MiB of private working set and Antigravity at 88.32 MiB. Both exited after refreshing the quota. These peaks are outside the resident figures above. Use manual refresh or a supported [status line](providers.md) to avoid scheduled client launches.

The [Cloudflare speed test](https://github.com/cloudflare/speedtest) starts only on request. The Rust helper transfers synthetic data. Quick and extended runs budget up to 12 MB and 40 MB of payload respectively, before network overhead. A bounded retry can use the remaining budget. The helper has 42 seconds and the parent enforces a 46-second limit.

The taskbar shows the last successful measurement. The history keeps up to 512 successful tests in `%LOCALAPPDATA%\Barlets\speed.json`. An interrupted run leaves the previous result intact. Latency and jitter describe HTTP requests. Short transfer tests can differ from [the full browser test](https://speed.cloudflare.com/).

## Repeat a measurement

With a single Barlets instance running, execute the following from the project root.

```powershell
cargo build --locked --release --bin measure
$barlets = Get-Process -Name barlets
./target/release/measure.exe attached 600 $barlets.Id
```

The tool writes samples to standard output and a summary to standard error. Attached mode leaves the monitored process running.
