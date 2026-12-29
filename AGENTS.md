# Barlets engineering rules

## Product

Barlets is a set of small, glanceable Windows indicators. Keep controls optional and status legible. Use one application, native Rust executables, x64 Windows 11 as the primary target. UI strings in Russian, identifiers in English. Use the custom Ink palette, white active controls on black, rounded selectors, high contrast, keyboard focus, reduced motion and system DPI. Keep eight settings sections, a matching light palette, and separate click targets for silent actions and destructive changes. Space, type and colour have to reinforce the hierarchy. Use restrained ambient movement on visible indicators by default. Honour reduced motion and provide an explicit energy-saving mode.

## Runtime

- Rust edition 2024, MSVC. Use windows-sys for Win32, windows for WinRT. Keep unsafe at the OS boundary. Document invariants, release resources on every path. No Explorer injection, DLL patches, privileged services or changes to shell preferences.
- Sleep in GetMessage or a blocking receive. Use events, coalesce redundant refreshes. Run HID, CLI, media queries and HTTP away from the UI thread. No unconditional render loop or polling for screen changes. Stop decorative timers in energy-saving mode and when the strip is hidden.
- No resident CLI, browser runtime, second GUI framework, remote analytics, database or update service. Evaluate new dependencies against a stated need and measure their effect.
- Target private working set p95 <= 7 MiB and CPU < 0.1% of the machine over 10 min at idle with the strip visible. This is a measurement target. Report total working set, private commit, CPU time, and separate active and helper costs. Never trim memory to improve reported numbers.
- Prefer disabled or absent data to made-up numbers. A genuine zero, stale value, connection failure, unknown quota, disabled provider and currency balance are different states. Use actual quota periods. Never refill a quota on a timer.
- Select and control the same media session. Only use supported controls. A browser ID cannot establish the exact website. No sound recording, input hooks or scanning tab titles.

## Boundaries

Keep private data local. Never commit user caches, account data, API responses, logs, local paths or screenshots with real user data. Accept quota-only snapshots through documented interfaces. Do not copy tokens or read chat history. Changes to external account state require a deliberate user action. No automatic changes to client configuration or autostart. Document external licenses before importing any implementation.

## Delivery

Test decisions independently of Win32. For changes to behavior, reproduce failures with tests, then verify the fix. Run cargo fmt --check, cargo test --locked --all-targets, a release build, and the UI smoke checks. Run clippy where available. Exercise both themes, keyboard dismissal, correct stale-data handling, settings persistence, 100% and high DPI. For performance-sensitive changes repeat the benchmark and record relevant conditions. No public release without an explicit decision about code licensing and third-party integrations.

## Installation and updates

Use the stable channel of this repository, with no embedded GitHub credentials. Check every 30 minutes while enabled, separately from 10-minute AI refreshes and manual-only speed tests. Keep the signer separate from all published payloads. Validate the exact signed manifest and installer, extract only allowlisted files, and test failure handling using a temporary install tree. Never use a user's actual Windows startup entries, personal shortcuts, media library, or mute state as a test fixture. Run tools/package.ps1 before checking the delivery bundle feature.
