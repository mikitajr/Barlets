<p align="center">
  <img src="docs/images/barlets.webp" alt="Barlets" width="100%">
</p>

<h3 align="center">Music, batteries and AI limits on your Windows taskbar</h3>

<p align="center">
  <a href="https://github.com/mikitajr/Barlets/releases/latest/download/BarletsSetup-x64.exe"><strong>Download for Windows 11</strong></a> &nbsp; / &nbsp;
  <a href="https://github.com/mikitajr/Barlets/releases/latest/download/Barlets-portable-x64.zip">Portable ZIP</a> &nbsp; / &nbsp;
  <a href="https://github.com/mikitajr/Barlets/releases/latest">Release notes</a>
</p>

<p align="center">
  <a href="docs/gallery.md">Explore the interface</a> &nbsp; / &nbsp;
  <a href="docs/performance.md">Performance</a> &nbsp; / &nbsp;
  <a href="docs/updates.md">Updates</a> &nbsp; / &nbsp;
  <a href="docs/privacy.md">Privacy</a>
</p>

![Playback controls, three AI quotas, wireless batteries, live network traffic, mixer, microphone, download progress and brightness](docs/images/taskbar.gif)

Choose widgets in **Taskbar**, drag them into place and decide [which screens show each one](docs/gallery.md#give-each-screen-a-job). Set up a [shortcut](docs/gallery.md#shortcuts) to bring up a card or mute the mic. Pin a card to keep it open.

### New in 0.1.10

When your mouse goes to sleep, its [battery indicator](docs/devices.md#when-a-device-goes-to-sleep) keeps its color for an hour. After that, hover to see when Barlets last read the charge.

Once an [automatic update](docs/updates.md#update-notifications) finishes, select **What’s new** in the notification to see what changed.

### Brightness and taskbar tools

Scroll over **Brightness** to adjust just that monitor. Turn on linked controls for the whole desk, or set a [daily schedule](docs/tools.md#schedule-a-change) for selected screens. Each change takes two seconds.

<p align="center">
  <a href="docs/tools.md#schedule-a-change"><img src="docs/images/tools-schedule.png" alt="A three-step daily brightness schedule for two monitors" width="59%"></a>
  <a href="docs/tools.md#watch-resource-use"><img src="docs/images/tools-system.png" alt="CPU, memory and GPU history with the five busiest apps" width="30%"></a>
</p>

Add a **timer, stopwatch, alarm or system monitor**. Give each widget its own [icon and readout](docs/tools.md#choose-a-look-for-each-widget). Save different setups for work, gaming and recording, then [take them to another PC](docs/tools.md#keep-a-layout-for-each-activity).

<p align="center">
  <img src="docs/images/glances.png" alt="Hover cards for AI limits, devices and downloads on the taskbar" width="648">
</p>

### Follow a download without keeping a window open

Paste a link to a file, a public media page or a photo gallery. Choose a video quality, then add the next link while the first one downloads. A taskbar indicator tracks progress after you close the card. [How downloads work](docs/downloads.md)

<p align="center">
  <img src="docs/images/link.png" alt="Paste a link and choose a destination folder" width="42%">
  &nbsp;&nbsp;
  <img src="docs/images/download.png" alt="Video preview with progress, speed and time remaining" width="42%">
</p>

### Control music and sound

**Music** follows the [players you choose](docs/music.md), including desktop players and your browser directly through Windows media sessions. Click a player to open its controls, or scroll over it to adjust that app's volume. Hold **Shift** and scroll to seek five seconds. Put the buttons before the cover to keep them in place as titles change.

**Mixer and microphone** put individual app volumes, audio outputs and mic mute within reach. Scroll over the mixer icon to adjust master output volume. Give your microphone a taskbar button or record your own shortcut.

<p align="center">
  <img src="docs/images/player.png" alt="Now playing with album art and playback controls" width="38%">
  &nbsp;&nbsp;
  <img src="docs/images/mixer.png" alt="Separate volume sliders for apps, with microphone and audio output controls" width="42%">
</p>

### Check usage and network speed

**AI limits** show five-hour and weekly windows. [Keep work and personal profiles side by side](docs/providers.md#profiles-on-this-computer). Hover for a usage forecast and get a notification when a quota resets.

**Network** shows live transfers in one line. Start a Cloudflare test on demand and compare download, upload, ping and jitter across previous runs.

<p align="center">
  <img src="docs/images/limits.png" alt="Remaining AI limits and reset times" width="40%">
  &nbsp;&nbsp;
  <img src="docs/images/speed.png" alt="Download and upload curves with recent network tests" width="41%">
</p>

### Twelve ways to read a battery

![Twelve battery styles change color from 68 percent down to 14 percent and back](docs/images/styles.gif)

By default, the indicator changes color as the battery drains. You can also choose a fixed color. Pick an icon and indicator style for each device. A wired keyboard stays in the device list. [Supported hardware and alerts](docs/devices.md)

---

**Windows 11 x64** &nbsp; / &nbsp; **Native Rust** &nbsp; / &nbsp; [**14 languages**](docs/gallery.md#in-your-language)

<details>
<summary>Build locally</summary>

Use Rust MSVC and the Windows SDK.

```powershell
cargo build --release --locked --bin barlets
pwsh -File ./tools/package.ps1
```

The second command builds the installer and portable ZIP in `dist/local`. [Packaging and updates](docs/updates.md)

</details>
