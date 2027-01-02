[Barlets](../README.md) / Measurements

# What runs in the background

The resident Windows process uses Rust, Win32 child windows, DirectWrite for text and tiny-skia for vector drawing. It sleeps between messages. Only visible indicators need animation frames. Battery and AI highlights reuse the existing pixels. Windows reduced motion turns off decorative effects.

The player subscribes to media changes. Barlets subscribes to position changes while the player card or a visible taskbar progress bar needs them. A progress bar wakes at the next visible step. Visible active player effects sample scalar [peak meters](music.md#peak-meters) on ~64 ms frames without recording audio or polling at idle. Hover cards for AI limits, devices and downloads reuse one window and need no background polling. The optional browser adapter runs only with the player and browser music enabled. The mixer uses Windows session events. Scrolling over the mixer starts a short-lived volume worker. It combines pending wheel steps in constant space and checks the output before applying each change. After 115 ms of quiet it reads back the master volume. A mismatch gets up to two additional reads. The worker retires 500 ms after confirmation. The meter holds for 1.3 seconds after the last step and fades over 140 ms. Device reads and quota refreshes run outside the window callback. There is no resident browser engine or update service.

The [brightness schedule](tools.md#schedule-a-change) arms one timer for the next local time. At the event a worker reads the current levels, skips unchanged hardware steps and verifies the final level. The two-second ramp uses elapsed time, so slow devices skip intermediate steps. Manual input takes priority. Between scheduled changes there is no brightness polling.

The system monitor keeps up to 30 samples, one every two seconds. App names and rankings are collected only with the details card open. Choosing a plain icon with all metrics off stops idle sampling. Microphone visibility uses capture-session events and a five-minute grace period.

Barlets reuses cropped DirectWrite text masks for unchanged labels. Each drawing surface keeps at most 96 KiB of mask pixels. Text, language, font, layout and DPI changes invalidate the affected masks. Changing only a color reuses them. The animation updates a list of highlighted pixels without laying out text or allocating memory for each frame.

When [usage statistics](privacy.md) are disabled, the app creates no reporting timer, worker or journal. Participating installations use a one-shot timer and start a worker only when a report is due. Repeated interactions with the same widget during a UTC day only check a flag in memory. In a release-mode simulation of 16 days offline, the seven-day journal peaked at 1,807 bytes. This measured the local queue with simulated acknowledgements and no network traffic.

Global shortcuts use Windows hotkey registration. Disabled assignments hold no keys. The recorder handles key messages only while a row is selected. Clipboard access runs on demand for the Downloads shortcut. There is no background keyboard or clipboard polling.

## Taskbar placement

When two widgets target the same edge, Barlets first checks whether the preferred placement already gives the best possible result. Ambiguous cases still go through the full layout search.

In a local optimized build, the four-widget starting layout took a median of 0.15 µs to place. With a wide group of devices the layout needed to move AI limits farther left and took 2.41 µs. The earlier five-widget layout took 0.34 µs on the same machine.

The test ran seven batches of 25,000 placements on a simulated 1920 × 1080 taskbar at 100% scale with two reserved spans. It measured layout computation alone.

## Display checks

Run `cargo test --locked --bin barlets cards_fit_scaled_desktops` for window placement, including screens to the left and above the primary display. Run `cargo test --locked --lib layout::` for taskbar spacing and blocked regions. The calculations use synthetic work areas and leave Windows display settings unchanged.

Run `cargo test --locked --lib viewport_tests -- --ignored --nocapture --test-threads=1` to exercise the Windows renderer without changing the desktop. It measures translated labels, checks control targets and saves sample panels and a CSV in `target/scaled`. The update history test measures the vertical centers of the rendered date, row and arrow across 14 languages, three window widths, two themes and ten scales from 100% to 300%. A separate interactive desktop test covers integration with Explorer.

For 0.1.8, the native renderer checked 1,148 tool layouts, 1,274 conditional states, 3,276 settings layouts and 336 shortcut states. No label exceeded its slot. Across 840 history layouts the largest measured date offset from the row center was 0.89 DIP.

## Measured on Windows 11 x64

The idle target is a private working set at or below 7 MiB at the 95th percentile and average CPU below 0.1% of the machine. Total working set includes shared pages. Private commit includes private allocations that can be paged out.

The [measurement tool](../src/bin/measure.rs) samples after a four-second warm-up, then every five seconds. A ten-minute run contains 121 samples. Process CPU time is the sum of user and kernel time. CPU share divides that time by elapsed wall time and the number of logical processors. No working set trimming is performed. The tool also reports [process cycles](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryprocesscycletime) to distinguish brief bursts of work from inactivity. Cycle counts are hardware dependent.

### Barlets 0.1.8

These release-mode measurements ran on an isolated Windows desktop with two taskbars and 12 logical processors. No working set trimming was used.

| Scenario | Duration | Private p95 | Total p95 | Commit p95 | CPU time | Machine CPU |
|:--|--:|--:|--:|--:|--:|--:|
| Simulated first run, paused track | 600 s | 3.36 MiB | 20.37 MiB | 5.22 MiB | Below resolution | — |
| Running timer, system monitor, brightness on two screens | 120 s | 4.80 MiB | 24.60 MiB | 6.84 MiB | 0.125 s | 0.0087% |
| Live sources, paused track | 90 s | 4.86 MiB | 34.49 MiB | 7.00 MiB | 0.031 s | 0.0029% |
| Three simulated players | 60 s | 4.03 MiB | 21.00 MiB | 5.78 MiB | Below resolution | — |

The first run used sample devices, three sample quotas and a paused track. The tools run read actual system counters and two monitor levels with the cards closed. It never wrote brightness values. The live run used the measurement profile and local device and media sources. It ran separately from the installed application.

A CPU time below the resolution of the Windows process timer still represents work. The idle sample used 10.02 million cycles per second and the three-player animation used 49.67 million cycles per second. Hardware, drivers and visible widgets affect both memory and CPU.

<details>
<summary>Earlier releases and test builds</summary>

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

</details>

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

## Player and hover cards

Barlets uses a single taskbar window per player group. Its animation updates the playing sections of that window. Paused sessions retain their own controls. Players open on click. Moving between nearby AI, device or download items with no hover delay keeps the same preview popup open.

Notifications and hover cards share a 240 ms entrance and a 176 ms exit, and clicking a hover preview expands it into the full panel over 268 ms. Barlets reuses the rendered pixels during motion. It submits position, visible height and opacity together through [UpdateLayeredWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow). The visible edge stays clear of the taskbar. The animation uses elapsed time and a temporary [window timer](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-settimer). At rest, a notification schedules just one wake-up for dismissal. Windows reduced motion skips these transitions.

The 0.1.5 measurements below used optimized Windows x64 builds on a 12-thread machine. The synthetic runs use a separate desktop with two test taskbars. First run, single player and two screens were measured before the last 0.1.5 settings changes. Three players uses the final 0.1.5 group layout. Private and total working sets and commit are 95th percentiles.

| Scenario | Time | Private | Total | Commit | Machine CPU | Cycles per second |
|:--|--:|--:|--:|--:|--:|--:|
| First run with a paused track | 600 s | 3.09 MiB | 19.43 MiB | 4.79 MiB | 0.0122% | 8.0 M |
| One playing track | 100 s | 3.15 MiB | 19.43 MiB | 4.84 MiB | 0.0352% | 17.3 M |
| Three playing tracks | 120 s | 3.67 MiB | 20.09 MiB | 5.36 MiB | Below resolution | 22.9 M |
| One track on two screens | 100 s | 3.32 MiB | 19.73 MiB | 5.02 MiB | 0.0443% | 30.2 M |
| Live desktop, group enabled, instant appearance | 600 s | 4.65 MiB | 33.26 MiB | 6.73 MiB | 0.0069% | 7.6 M |
| Live desktop, group enabled, slide and fade | 600 s | 4.50 MiB | 32.82 MiB | 6.42 MiB | 0.0132% | 7.0 M |

Both live runs sampled the main process every five seconds on a two-screen Windows desktop with zero hover delay. Two media sessions were available at launch. Activity can change during a real run. See the [controlled hover comparison](#frequent-hover-changes) for the cost of opening cards repeatedly.

The raw process time counter can miss short bursts. During the three-player run it reported no increase while the app drew 3,095 animation frames. Use the cycle column when comparing these workloads on the same machine.

### Frequent hover changes

In a 0.1.5 desktop test recorded when players still used hover cards, the pointer alternated between a player and an AI profile once per second. Each card received a pointer leave after 460 ms. The two builds ran in A, B, B, A order, with 60 open and close cycles per run. Each row covers two runs. CPU and cycles are time-weighted averages for the Barlets process. The private memory column gives the higher of the two 95th percentiles.

| Hover at 0 ms | Opens | Machine CPU | Cycles per second | Private memory | GDI / USER objects at start and end |
|:--|--:|--:|--:|--:|--:|
| A, instant appearance | 120 | 0.070% | 40.4 M | 3.36 MiB | 14 / 14 |
| B, slide and fade | 120 | 0.089% | 66.5 M | 3.38 MiB | 14 / 14 |

The moving card passed through a median of 23 distinct vertical positions per open and close cycle. The 200 ms grace period lets the pointer cross from the taskbar into the card. The card reverses direction if the pointer returns before the exit completes.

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
