[Barlets](../README.md) / AI limits

# What each indicator means

Barlets displays the remaining quota for a real usage window. Pick a short window, weekly window or the smallest remaining percentage for the taskbar. Open the card to compare all reported windows. The clock switches between time remaining and the local reset time.

A detected app alone never creates a percentage. A stale report keeps its age, and reaching the reset time does not create a full quota. A zero balance is different from missing data.

## Choose a taskbar style

Open **Appearance → AI limit style**. Hover over a preset for a preview. Choose a service for an individual style or select **All** to apply a change to every service. Selecting **Regular** under **All** clears every weight override, even if Regular is already highlighted. Individual choices for spacing or style stay in place. Choose **Inherit** to restore all shared choices for one service.

Adjust the stroke weight, spacing and shimmer in the gallery. A percentage can appear in any of the twelve styles. For a balance or request count, choose **Number** beside the logo or **Stacked** underneath. Both show the actual value without assuming a maximum.

Use **Taskbar → Scale** to resize AI indicators together with the other widgets. Pick a layout for the details card at the bottom of **Appearance → AI limit style → All**. The **AI limits** section controls the usage window, refresh interval and visible sources. **Refresh** spins during a scan and shows the result for three seconds.

## Profiles on this computer

Use your apps as usual. When a client reports a different account, Barlets adds a separate row and keeps the previous reading with its age. Open **AI limits → Profiles** to rename a profile or hide its taskbar indicator. Hiding an indicator keeps the reading in the details card. Small numbers match accounts on the taskbar to the same accounts in the card. The four available slots go to distinct services first. Open the card to see any additional accounts.

<p align="center">
  <img src="images/profiles.png" alt="Profile names and separate taskbar switches for two Codex accounts and Antigravity" width="706">
</p>

**Profiles** shows the email address that Codex or Antigravity confirms during a refresh. Two workspaces can share an address and keep separate readings. If the client omits the address, the profile keeps its number and any name you chose.

Only the Profiles page displays these addresses. Barlets stores them separately in `profile-emails.dpapi`, protected for the current Windows user with [Windows data protection](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata). They stay out of quota reports, taskbar cards and usage statistics. A record is matched to the service, profile and reading time. Addresses expire after 30 days and are removed on the next successful profile write.

Numbers follow the order in which the accounts were found. Switching back to an earlier account keeps its number and any custom name. When automatic checks are enabled, opening **AI limits** or **Profiles** can check the current client identity. Reopening within 20 seconds reuses the check. If the identity is unchanged, Barlets skips the extra quota request. **Refresh** asks the available clients for new readings immediately.

Barlets checks the current account before and after each native quota request. If the account changes during a check, Barlets discards that reply. A local alias identifies the account without saving the account email in the reports. Different conversations under one account share its quota.

- **Codex** uses the first-party [account and rate-limit methods](https://developers.openai.com/codex/app-server/). Barlets recognises each account automatically and distinguishes workspaces when the client reports the quota owner. If the running environment sets a separate [Codex home](https://learn.chatgpt.com/docs/config-file/environment-variables), Barlets also checks an existing standard home during a full refresh. It never searches for other directories.
- **Antigravity** uses [`agy login --status`](https://antigravity.google/docs/cli/reference/) to identify the current account. The previous account keeps its last report. Barlets cannot refresh an inactive account that the client does not expose.
- **Claude Code** status lines from separate [`CLAUDE_CONFIG_DIR` locations](https://code.claude.com/docs/en/settings) get separate local labels. You can also name an import explicitly.

The client decides which accounts it can report. When it only exposes the current account, a previously unseen inactive account cannot be listed. The earlier reading stays visible after switching. After one hour the taskbar clears its percentage and the card dims the previous reading and shows its age. A stale report never triggers a reset reminder.

Barlets does not depend on a session manager, switch accounts, read chats or copy login files. A first-party client may contact its own service to refresh a reading.

## Usage forecast

Enable **Quota consumption forecast** in **AI limits**. Hover over a quota row to see the estimate and the observed change in the account header. All reported windows keep their normal row height.

<p align="center"><img src="images/tools-limits.png" alt="Recent pace for one five-hour quota in the account header" width="390"></p>

Each estimate needs at least three readings from the same window spanning 30 minutes, with two distinct drops and at least two percentage points spent. A change in pace can make the estimate inaccurate. The samples stay in memory and use the normal refresh cycle.

## Reset reminders

A clock appears when **more than 50% remains** and **less than 24 hours** are left before reset. The taskbar uses the selected window. The card checks each window separately. The logo catches a brief highlight when shimmer and system animations are enabled. The clock stays visible with motion disabled.

Use the bell for a single window or enable **Notify when a limit resets** for ongoing alerts. A fresh allowance and a later reset time confirm the reset. A countdown reaching zero on its own cannot trigger a notification.

## Automatic sources

- **Codex** uses `account/rateLimits/read` from the local [app server](https://developers.openai.com/codex/app-server/).
- **Antigravity** reads the local [usage command](https://antigravity.google/docs/cli/commands/usage/) or a configured [status line](https://antigravity.google/docs/cli/statusline/). Barlets uses the absolute reset time when both a timestamp and a countdown are available.
- **Claude Code** can supply [status line data](https://code.claude.com/docs/en/statusline) containing `rate_limits`. A managed account can also report [spend limits](https://code.claude.com/docs/en/statusline#spend-limit-fields) and overages. The client must be configured by its owner.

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

## Separate imports

For a custom integration that sends multiple independent reports, each source can supply a stable profile ID. For example, pipe a quota report into `./barlets-feed.exe --snapshot codex --profile-id studio --profile-label Studio`. The same options work with `--stdin`, `--statusline` and an explicit `--refresh` of the currently signed-in client. A profile name labels a reading. It never selects a login.

Use up to 80 lowercase ASCII letters, digits, hyphens or underscores for the ID. Begin and end with a letter or digit. The optional label defaults to the ID and must fit in 32 characters. Use a short label for a longer ID. Barlets keeps up to 16 named reports per provider. Reusing an ID updates that report.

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

Input is limited to 256 KiB. Local reports under `%LOCALAPPDATA%\Barlets` contain normalized readings, timestamps and optional profile labels and IDs. Profile preferences contain only local identifiers, optional names and taskbar visibility. Keep credentials and conversation content out of the input.
