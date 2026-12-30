[Barlets](../README.md) / Measurements

# What runs in the background

The resident Windows process uses Rust, Win32 child windows, DirectWrite for text and tiny-skia for vector drawing. It sleeps between messages. Only visible indicators need animation frames. Battery and AI highlights reuse the existing pixels. Windows reduced motion turns off decorative effects.

The player subscribes to media changes. Native position updates stop when the player card closes. The optional browser adapter runs only with the player and browser music enabled. The mixer uses Windows session events. Device reads and quota refreshes run outside the window callback. There is no resident browser engine or update service.

The 0.1.4 preview reuses cropped DirectWrite text masks for unchanged labels. Each drawing surface keeps at most 96 KiB of mask pixels. Text, language, font, layout and DPI changes invalidate the affected masks. Changing only a color reuses them. The animation updates a list of highlighted pixels without laying out text or allocating memory for each frame.

## Measured on Windows 11 x64

The idle target is a private working set at or below 7 MiB at the 95th percentile and average CPU below 0.1% of the machine. Total working set includes shared pages. Private commit includes private allocations that can be paged out.

The [measurement tool](../src/bin/measure.rs) samples after a four-second warm-up, then every five seconds. A ten-minute run contains 121 samples. Process CPU time is the sum of user and kernel time. CPU share divides that time by elapsed wall time and the number of logical processors. No working set trimming is performed.

| Build and activity | Duration | Private p95 | Total p95 | Commit p95 | CPU time | Machine CPU |
|:--|--:|--:|--:|--:|--:|--:|
| 0.1.4 preview, indicator galleries | 600 s | 4.61 MiB | 33.86 MiB | 6.69 MiB | 1.438 s | 0.0200% |
| 0.1.4 preview, before galleries | 600 s | 5.96 MiB | 40.11 MiB | 8.77 MiB | 0.906 s | 0.0126% |
| 0.1.4 preview, final layout | 600 s | 4.40 MiB | 33.46 MiB | 6.42 MiB | 0.078 s | 0.0011% |
| 0.1.4 preview, first run | 600 s | 4.45 MiB | 33.82 MiB | 6.42 MiB | 0.203 s | 0.0028% |
| 0.1.3, live taskbar | 600 s | 6.89 MiB | 35.94 MiB | 9.32 MiB | 0.219 s | 0.0030% |
| 0.1.3, same process later | 600 s | 5.10 MiB | 34.06 MiB | 9.44 MiB | 0.188 s | 0.0026% |
| 0.1.2, live taskbar | 600 s | 6.02 MiB | 34.90 MiB | 8.02 MiB | 0.516 s | 0.0072% |

The indicator gallery run started with a fresh process, two AI readings in **Full** size and no active wireless battery reading. The previous run used a long-running process with the old **Compact** size. The PC had 12 logical processors. Device connectivity and time since launch differed, so the two live runs cannot isolate the cost of the new controls. Both rows describe the resident Barlets process. Other test and build processes ran separately.

The 0.1.4 first run and final layout measurements cover the change to the Displays settings page. Both ran on two 1080p displays at 100% scale with 12 logical processors. Music, AI limits, network speed, mixer, microphone and Downloads were visible on the primary taskbar. Wireless devices had no current reading, the wired keyboard stayed in the device list and no transfer was running. The browser adapter and live rates were off. These controls and idle conditions differ from earlier measurements.

The two earlier 0.1.3 runs used the same resident process on a PC with 12 logical processors and two 1080p displays at 100% scale. The controls were on the primary taskbar. Animation was enabled. The music filter selected Spotify. The browser adapter and mixer were off. Device connectivity, artwork, open windows and Windows memory management all affect the result.

## Repainting AI indicators

A local test drew three sample providers with the **Full** size and **Number** style on a 210 × 40 surface at 96 DPI. Both release builds used the same sample values. After five warm-up operations, each run took the median of 13 batches. The table shows the median of five runs per build on the same PC. The allocation counts cover calls to the Rust allocator.

| Operation | Before the galleries | With the galleries | Allocations before / after |
|:--|--:|--:|--:|
| Measure the strip | 138 ns | 63 ns | 1 / 0 |
| Redraw the same three readings | 855 µs | 16.9 µs | 40 / 4 |
| Animate one highlight frame | 1.15 µs | 1.27 µs | 0 / 0 |

The redraw uses the previous frame’s text masks. A new string still needs text layout and rasterization. The larger service logos have more pixels to animate. The cost of the highlight includes only the in-memory pixel update. These measurements exclude the Windows compositor, application startup and queries to AI clients.

## Playback on two screens

The `dual-play` scenario shows a simulated track, battery outlines and AI readings on both taskbars. In a 45-second run of the 0.1.4 preview, p95 was 3.31 MiB private, 19.86 MiB total and 4.99 MiB committed. The process CPU counter did not advance between samples. The animation ran throughout, so this cannot establish zero CPU use. This scenario uses sample data and excludes live device queries and client commands.

## Downloads in the preview

Direct files use a Rust worker only while active. A compatible H.264 and AAC pair can be combined locally without launching FFmpeg. Memory used for transfers, thumbnails and track indexes is separate from the idle measurement.

The optional [download tools](downloads.md#optional-tools) run only to resolve a link. We measured each tool and its child processes twice, first with existing local installations and then with the standalone executables offered in Downloads. The gallery test resolved two Imgur and two Pinterest links per setup. The video test resolved a single YouTube link.

| Metadata request | Elapsed | Peak private commit | CPU time |
|:--|--:|--:|--:|
| gallery-dl, local | 0.63–1.02 s each | 34.40–37.50 MiB | 0.36–0.48 s each |
| gallery-dl 1.32.23, standalone | 1.20–1.56 s each | 36.23–39.43 MiB | 0.64–0.75 s each |
| yt-dlp, local | 1.86 s | 56.55 MiB | 0.89 s |
| yt-dlp 2026.12.12, standalone | 2.46 s | 66.68 MiB | 1.39 s |

These values describe short-lived allocations in other processes. They are measured differently from the resident working set. The tools exited before the media transfer. The figures exclude installation and file download time.

## Optional browser adapter

A standalone Rust test measured the listener and a simulated local player. The test process used 0.66 MiB of private working set at p95 while listening and 0.85 MiB during simulated playback, including the test client. Each interval lasted 45 seconds. The 52 routine position updates triggered no additional player notifications. This test excludes the browser, extension and main Barlets window.

## Temporary work

Client commands have their own process costs. In earlier individual runs on this PC, Codex peaked at 20.36 MiB of private working set and Antigravity at 88.32 MiB. Both exited after refreshing the quota. These peaks are outside the resident figures above. Use manual refresh or a supported [status line](providers.md) to avoid scheduled client launches.

The [Cloudflare speed test](https://github.com/cloudflare/speedtest) starts only on request. The Rust helper transfers synthetic data. Quick and extended runs budget up to 12 MB and 40 MB of payload respectively, before network overhead. A bounded retry can use the remaining budget. The helper has 42 seconds and the parent enforces a 46-second limit.

The 0.1.4 taskbar can show an icon, the last successful measurement in Mbps, or live receive and send rates in bytes per second. The history keeps up to 512 successful tests in `%LOCALAPPDATA%\Barlets\speed.json`. An interrupted run leaves the previous result intact. Latency and jitter describe HTTP requests. Short transfer tests can differ from [the full browser test](https://speed.cloudflare.com/).

## Local traffic

Live rates use the [Windows interface counters](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2ex) for active hardware Ethernet, Wi-Fi and cellular adapters. The meter includes LAN transfers and skips virtual interfaces to avoid double counting. It reads no packets and sends no traffic. A dash means there is no reliable sample yet.

In the 0.1.4 preview a single worker serves every display. It samples about once per second during transfers and every two seconds on a quiet link. It stops while all traffic indicators are hidden or a speed test is running. A separate 45-second live traffic sample used 4.86 MiB private at p95 and 0.041% of the machine's CPU.

## Repeat a measurement

With a single Barlets instance running, execute the following from the project root.

```powershell
cargo build --locked --release --bin measure
$barlets = Get-Process -Name barlets
./target/release/measure.exe attached 600 $barlets.Id
```

The tool writes samples to standard output and a summary to standard error. Attached mode leaves the monitored process running.
