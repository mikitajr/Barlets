[Barlets](../README.md) / AI limits

# What each indicator means

Barlets displays the remaining quota for a real usage window. Pick a short window, weekly window or the smallest remaining percentage for the taskbar. Open the card to compare all reported windows. The clock switches between time remaining and the local reset time.

A detected app alone never creates a percentage. A stale report keeps its age, and reaching the reset time does not create a full quota. A zero balance is different from missing data.

## Choose a taskbar style

In the 0.1.4 preview, open **Taskbar → AI limits**. Hover over a preset for a preview. Choose a service for an individual style or select **All** to apply a change to every service. Selecting **Regular** under **All** clears every weight override, even if Regular is already highlighted. Individual choices for spacing or style stay in place. Choose **Inherit** to restore all shared choices for one service.

Use **Full** or **Mini**, then adjust the stroke weight, spacing and shimmer. A percentage can appear in any of the twelve styles. For a balance or request count, choose **Number** beside the logo or **Stacked** underneath. Both show the actual value without assuming a maximum.

Set the shared size in **Display → AI limits**. Pick a layout for the details card at the bottom of **Taskbar → AI limits → All**. The **AI limits** section controls the usage window, refresh interval and visible sources. **Refresh** spins during a scan and shows the result for three seconds.

## Automatic sources

- **Codex** uses `account/rateLimits/read` from the local [app server](https://developers.openai.com/codex/app-server/).
- **Antigravity** reads the local [usage command](https://antigravity.google/docs/cli/commands/usage/) or a configured [status line](https://antigravity.google/docs/cli/statusline/). The 0.1.4 preview gives the absolute reset time priority over a countdown when both are available.
- **Claude Code** can supply [status line data](https://code.claude.com/docs/en/statusline) containing `rate_limits`. In the 0.1.4 preview, a managed account can also report [spend limits](https://code.claude.com/docs/en/statusline#spend-limit-fields) and overages. The client must be configured by its owner.

The default refresh interval for supported commands is ten minutes. You can switch to thirty minutes or manual refresh. Commands run sequentially and close after each check. A status line can still send updates when scheduled checks are off. [Process measurements](performance.md)

## Local adapter

The installed and portable builds keep `barlets-feed.exe` next to the launcher. Run the following in that folder to list recognized clients and refresh a supported installation.

```powershell
./barlets-feed.exe --detect
./barlets-feed.exe --refresh codex
./barlets-feed.exe --refresh antigravity
```

For a client status line, pipe the JSON to `barlets-feed.exe --statusline claude` or `barlets-feed.exe --statusline antigravity`. Barlets leaves your existing client configuration alone.

The `--stdin` importer accepts quota data for `codex`, `antigravity`, `claude`, `grok`, `kimi`, `deepseek`, `gemini` and `openrouter`. Imports require a source of your own. The [DeepSeek balance](https://api-docs.deepseek.com/api/get-user-balance/) stays in USD or CNY.

## A quota-only snapshot

For other supported clients, pass the actual quota JSON to `barlets-feed.exe --snapshot <provider>`. Use an ID from the [provider catalog](../src/providers.rs). This example illustrates the format. Importing it would replace an existing reading.

```json
{
  "windows": [
    {"period": "5h", "remainingPercent": 72.5, "resetsAt": "2030-01-01T10:00:00Z"},
    {"period": "weekly", "remainingCount": 41}
  ]
}
```

Supply one to five distinct periods from `5h`, `daily`, `weekly`, `monthly` and `total`. Each needs either a percentage from 0 to 100 or a nonnegative integer count. Optional `capturedAt` and `resetsAt` accept RFC 3339 or Unix seconds or milliseconds. Use the balance importer for DeepSeek.

Input is limited to 256 KiB. Only normalized readings and timestamps are saved under `%LOCALAPPDATA%\Barlets`. Keep credentials and conversation content out of the input.
