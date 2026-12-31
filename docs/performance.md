[Barlets](../README.md) / Measurements

# What runs in the background

The resident Windows process uses Rust, Win32 child windows, DirectWrite for text and tiny-skia for vector drawing. It sleeps between messages. Only visible indicators need animation frames. Battery and AI highlights reuse the existing pixels. Windows reduced motion turns off decorative effects.

The player subscribes to media changes. Barlets subscribes to position changes while the player card, a player preview or a visible taskbar progress bar needs them. A progress bar wakes at the next visible step. Hover cards reuse one window and need no background polling. The optional browser adapter runs only with the player and browser music enabled. The mixer uses Windows session events. Scrolling over the mixer starts a short-lived volume worker. It combines pending wheel steps in constant space and checks the output before applying each change. After 115 ms of quiet it reads back the master volume. A mismatch gets up to two additional reads. The worker retires 500 ms after confirmation. The meter holds for 1.3 seconds after the last step and fades over 140 ms. Device reads and quota refreshes run outside the window callback. There is no resident browser engine or update service.

Barlets reuses cropped DirectWrite text masks for unchanged labels. Each drawing surface keeps at most 96 KiB of mask pixels. Text, language, font, layout and DPI changes invalidate the affected masks. Changing only a color reuses them. The animation updates a list of highlighted pixels without laying out text or allocating memory for each frame.

When [usage statistics](privacy.md) are disabled, the app creates no reporting timer, worker or journal. Participating installations use a one-shot timer and start a worker only when a report is due. Repeated interactions with the same widget during a UTC day only check a flag in memory. In a release-mode simulation of 16 days offline, the seven-day journal peaked at 1,807 bytes. This measured the local queue with simulated acknowledgements and no network traffic.

Global shortcuts use Windows hotkey registration. Disabled assignments hold no keys. The recorder handles key messages only while a row is selected. Clipboard access runs on demand for the Downloads shortcut. There is no background keyboard or clipboard polling.

## Taskbar placement

When two widgets target the same edge, Barlets first checks whether the preferred placement already gives the best possible result. Ambiguous cases still go through the full layout search.

In a local release microbenchmark the first-run arrangement took 0.32–0.40 µs per placement, down from 12.33–13.32 µs. The test used a 1920 × 1080 taskbar at 100%, five visible widgets and two reserved spans. These times measure layout computation alone.

## Display checks

Run `cargo test --locked --bin barlets cards_fit_scaled_desktops` for window placement, including screens to the left and above the primary display. Run `cargo test --locked --lib layout::` for taskbar spacing and blocked regions. The calculations use synthetic work areas and leave Windows display settings unchanged.

Run `cargo test --locked --lib viewport_tests -- --ignored --nocapture --test-threads=1` to exercise the Windows renderer without changing the desktop. It measures translated labels, checks control targets and saves sample panels and a CSV in `target/scaled`. The update history test measures the vertical centers of the rendered date, row and arrow across 14 languages, three window widths, two themes and ten scales from 100% to 300%. A separate interactive desktop test covers integration with Explorer.

## Measured on Windows 11 x64

The idle target is a private working set at or below 7 MiB at the 95th percentile and average CPU below 0.1% of the machine. Total working set includes shared pages. Private commit includes private allocations that can be paged out.

The [measurement tool](../src/bin/measure.rs) samples after a four-second warm-up, then every five seconds. A ten-minute run contains 121 samples. Process CPU time is the sum of user and kernel time. CPU share divides that time by elapsed wall time and the number of logical processors. No working set trimming is performed. The tool also reports [process cycles](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryprocesscycletime) to distinguish brief bursts of work from inactivity. Cycle counts are hardware dependent.

| Build and activity | Duration | Private p95 | Total p95 | Commit p95 | CPU time | Machine CPU |
|:--|--:|--:|--:|--:|--:|--:|
| 0.1.4 preview, simulated first run with dynamic colors | 600 s | 3.07 MiB | 19.55 MiB | 4.75 MiB | Below resolution | — |
| 0.1.4 preview, simulated first-run layout | 600 s | 3.04 MiB | 19.29 MiB | 4.70 MiB | 0.719 s | 0.0100% |
| 0.1.4 preview, seven widgets after the history redesign | 600 s | 5.25 MiB | 34.51 MiB | 7.53 MiB | 1.703 s | 0.0237% |
| 0.1.4 preview, seven widgets with update history | 600 s | 5.63 MiB | 35.01 MiB | 8.18 MiB | 1.234 s | 0.0171% |
| 0.1.4 preview, seven widgets and live traffic | 600 s | 5.01 MiB | 35.46 MiB | 7.14 MiB | 1.406 s | 0.0195% |
| 0.1.4 preview, indicator galleries | 600 s | 4.61 MiB | 33.86 MiB | 6.69 MiB | 1.438 s | 0.0200% |
| 0.1.4 preview, before galleries | 600 s | 5.96 MiB | 40.11 MiB | 8.77 MiB | 0.906 s | 0.0126% |
| 0.1.4 preview, final layout | 600 s | 4.40 MiB | 33.46 MiB | 6.42 MiB | 0.078 s | 0.0011% |
| 0.1.4 preview, first run | 600 s | 4.45 MiB | 33.82 MiB | 6.42 MiB | 0.203 s | 0.0028% |
| 0.1.3, live taskbar | 600 s | 6.89 MiB | 35.94 MiB | 9.32 MiB | 0.219 s | 0.0030% |
| 0.1.3, same process later | 600 s | 5.10 MiB | 34.06 MiB | 9.44 MiB | 0.188 s | 0.0026% |
| 0.1.2, live taskbar | 600 s | 6.02 MiB | 34.90 MiB | 8.02 MiB | 0.516 s | 0.0072% |

Both simulated `first-run` tests used a paused sample track, three quota records and simulated devices on an isolated Windows desktop with two taskbars and 12 logical processors. Neither run polled physical devices, accounts or the tray. Real sessions can require additional memory.

With dynamic colors enabled, the median private working set was 2.97 MiB and the median total was 19.42 MiB. The process CPU counter recorded no increase between the first and last samples despite 15,588 highlight updates. This run cannot establish an exact CPU percentage.

The three seven-widget runs used two 1920 × 1080 monitors at 100%, 12 logical processors and a locked primary taskbar. All seven widgets were visible, including the microphone, battery and live network rates. The traffic meter reads local counters once per second. No Cloudflare test ran during the measurements. The last run preceded a label change on the first update check. These samples cover the resident process with diagnostics and builds running separately.

The indicator gallery run started with a fresh process, two AI readings in **Full** size and no active wireless battery reading. The previous run used a long-running process with the old **Compact** size. The PC had 12 logical processors. Device connectivity and time since launch differed, so the two live runs cannot isolate the cost of the new controls. Both rows describe the resident Barlets process. Other test and build processes ran separately.

The 0.1.4 first run and final layout measurements cover the change to the Displays settings page. Both ran on two 1080p displays at 100% scale with 12 logical processors. Music, AI limits, network speed, mixer, microphone and Downloads were visible on the primary taskbar. Wireless devices had no current reading, the wired keyboard stayed in the device list and no transfer was running. The browser adapter and live rates were off. These controls and idle conditions differ from earlier measurements.

The two earlier 0.1.3 runs used the same resident process on a PC with 12 logical processors and two 1080p displays at 100% scale. The controls were on the primary taskbar. Animation was enabled. The music filter selected Spotify. The browser adapter and mixer were off. Device connectivity, artwork, open windows and Windows memory management all affect the result.

## Update history rendering

A separate Windows test alternated between the update list and both release notes, switching light and dark themes on each pass. It rendered a 706 × 536 logical window at 150% with the real release renderer, a synthetic update state and a counting Rust allocator. The test excluded network activity and the desktop compositor.

After 120 warm-up frames, the test recorded one sample every 450 frames for 9,000 redraws. All 21 checkpoints held 195,408 bytes across 91 live Rust allocations, six GDI objects and one USER object. Private commit for the entire test process varied from 8.93 to 10.74 MiB while the surface was open. After the test dropped the surface, private commit fell to 6.07 MiB. The Rust allocator only tracks memory requested through it. Windows bitmaps and DirectWrite use additional memory.

## Repainting AI indicators

A local test drew three sample providers with the **Full** size and **Number** style on a 210 × 40 surface at 96 DPI. Both release builds used the same sample values. After five warm-up operations, each run took the median of 13 batches. The table shows the median of five runs per build on the same PC. The allocation counts cover calls to the Rust allocator.

| Operation | Before the galleries | With the galleries | Allocations before / after |
|:--|--:|--:|--:|
| Measure the strip | 138 ns | 63 ns | 1 / 0 |
| Redraw the same three readings | 855 µs | 16.9 µs | 40 / 4 |
| Animate one highlight frame | 1.15 µs | 1.27 µs | 0 / 0 |

The redraw uses the previous frame’s text masks. A new string still needs text layout and rasterization. The larger service logos have more pixels to animate. The cost of the highlight includes only the in-memory pixel update. These measurements exclude the Windows compositor, application startup and queries to AI clients.

## Player and hover preview

The preview uses a single taskbar window per player group. Its animation updates the playing sections of that window. Paused sessions retain their own controls. Moving between two items with no hover delay keeps the same popup open.

These are optimized Windows x64 builds on a 12-thread machine. The synthetic runs use a separate desktop with two test taskbars. First run, single player and two screens were measured before the last settings changes. Three players uses the final group layout. Private and total working sets and commit are 95th percentiles.

| Scenario | Time | Private | Total | Commit | Machine CPU | Cycles per second |
|:--|--:|--:|--:|--:|--:|--:|
| First run with a paused track | 600 s | 3.09 MiB | 19.43 MiB | 4.79 MiB | 0.0122% | 8.0 M |
| One playing track | 100 s | 3.15 MiB | 19.43 MiB | 4.84 MiB | 0.0352% | 17.3 M |
| Three playing tracks | 120 s | 3.67 MiB | 20.09 MiB | 5.36 MiB | Below resolution | 22.9 M |
| One track on two screens | 100 s | 3.32 MiB | 19.73 MiB | 5.02 MiB | 0.0443% | 30.2 M |
| Live desktop, group enabled, instant hover | 600 s | 4.65 MiB | 33.26 MiB | 6.73 MiB | 0.0069% | 7.6 M |

The live run sampled the main process on a two-screen Windows desktop every five seconds. Two media sessions were available at launch. Activity can change during a real run.

The raw process time counter can miss short bursts. During the three-player run it reported no increase while the app drew 3,095 animation frames. Use the cycle column when comparing these workloads on the same machine.

Run `cargo test --locked --lib translated_glances_fit -- --ignored --nocapture` to check the card labels in every locale. The desktop test `instant_hover_reuses_the_popup_and_releases_old_graphics_objects` switches between providers 128 times and compares the process's GDI and USER object counts.

## Playback on two screens

The `dual-play` scenario shows a simulated track, battery outlines and AI readings on both taskbars. In a 45-second run of the 0.1.4 preview, p95 was 3.31 MiB private, 19.86 MiB total and 4.99 MiB committed. The process CPU counter did not advance between samples. The animation ran throughout, so this cannot establish zero CPU use. This scenario uses sample data and excludes live device queries and client commands.

## Downloads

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

Client commands have their own process costs. In a read-only 0.1.4 test, the installed Codex client peaked at 20.32 MiB of private working set during a full read and Antigravity at 103.39 MiB. The Rust bridge stayed below 0.7 MiB in that run. Rechecking an unchanged account took 1.17 s for Codex and 0.44 s for Antigravity. These checks ran off the UI thread, one client at a time. The clients exited after the check. The resident figures above exclude these peaks. Manual refresh disables both scheduled and card-open account checks. A configured [status line](providers.md) can still deliver reports.

The [Cloudflare speed test](https://github.com/cloudflare/speedtest) starts only on request. The Rust helper transfers synthetic data. Quick and extended runs budget up to 12 MB and 40 MB of payload respectively, before network overhead. A bounded retry can use the remaining budget. The helper has 42 seconds and the parent enforces a 46-second limit.

The 0.1.4 taskbar can show an icon, the last successful measurement in Mbps, or live receive and send rates in bytes per second. The history keeps up to 512 successful tests in `%LOCALAPPDATA%\Barlets\speed.json`. An interrupted run leaves the previous result intact. Latency and jitter describe HTTP requests. Short transfer tests can differ from [the full browser test](https://speed.cloudflare.com/).

## Local traffic

Live rates use the [Windows interface counters](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2ex) for active hardware Ethernet, Wi-Fi and cellular adapters. The meter includes LAN transfers and skips virtual interfaces to avoid double counting. It reads no packets and sends no traffic. A dash means there is no reliable sample yet.

A single worker serves every display. It samples every second and calculates the rate from the actual elapsed time. It stops while all traffic indicators are hidden or a speed test is running. An earlier 45-second sample with the adaptive traffic interval used 4.86 MiB private at p95 and 0.041% of the machine's CPU.

## Repeat a measurement

With a single Barlets instance running, execute the following from the project root.

```powershell
cargo build --locked --release --bin measure
$barlets = Get-Process -Name barlets
./target/release/measure.exe attached 600 $barlets.Id
```

The tool writes samples to standard output and a summary to standard error. Attached mode leaves the monitored process running.
