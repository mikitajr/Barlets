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

![Playback controls, three AI quotas, wireless batteries, live network traffic, mixer, microphone and a download in progress](docs/images/taskbar.gif)

Choose which widgets to show in **Taskbar**. One scale fits the whole bar. Hover over **Mini** to preview it, then click to apply. Open **Player** to show the artist, title or both. Drag the controls into place on each monitor. [Choose displays for each control](docs/gallery.md#give-each-screen-a-job)

Assign [global shortcuts](docs/gallery.md#shortcuts) to bring up a card or mute the microphone. Each action starts off.

### New in 0.1.7

**Silk** and **Prism** join **Beat** and **Dots** in **Player**, with gentle rhythm-driven cover breathing across all four [peak-meter effects](docs/music.md#peak-meters). Wireless mice and peripherals stay on the taskbar with live battery levels [even while charging over a USB cable](docs/devices.md), and browsers work directly as [media sources](docs/music.md) without extensions. Drag any open card or settings window to move it, navigate with the Settings **Back** arrow or **Mouse4** / **Mouse5**, and click any AI, device or download widget or its [preview](docs/gallery.md#preview-a-single-item) to expand it smoothly into the full panel.

<p align="center">
  <img src="docs/images/glances.png" alt="Hover cards for AI limits, devices and downloads on the taskbar" width="648">
</p>

### Follow a download without keeping a window open

Paste a link to a file, a public media page or a photo gallery. A ring on the taskbar tracks progress when you close the card. Reopen it to pause, resume or find the saved files. [How downloads work](docs/downloads.md)

<p align="center">
  <img src="docs/images/link.png" alt="Paste a link and choose a destination folder" width="42%">
  &nbsp;&nbsp;
  <img src="docs/images/download.png" alt="Video preview with progress, speed and time remaining" width="42%">
</p>

### Control music and sound

**Music** follows the [players you choose](docs/music.md), including desktop players and your browser directly through Windows media sessions. Click a player to open its controls, or scroll over it to adjust that app's volume. Pause, skip, seek or copy the track and artist.

**Mixer and microphone** put individual app volumes, audio outputs and mic mute within reach. Scroll over the mixer icon to adjust master output volume. Give your microphone a taskbar button or record your own shortcut.

<p align="center">
  <img src="docs/images/player.png" alt="Now playing with album art and playback controls" width="38%">
  &nbsp;&nbsp;
  <img src="docs/images/mixer.png" alt="Separate volume sliders for apps, with microphone and audio output controls" width="42%">
</p>

### Check usage and network speed

**AI limits** show five-hour and weekly windows. [Keep work and personal profiles side by side](docs/providers.md#profiles-on-this-computer). A small clock flags a window with more than half its quota left and less than a day to use it.

**Network** shows live transfers in one line. Start a Cloudflare test on demand and compare download, upload, ping and jitter across previous runs.

<p align="center">
  <img src="docs/images/limits.png" alt="Remaining AI limits and reset times" width="40%">
  &nbsp;&nbsp;
  <img src="docs/images/speed.png" alt="Download and upload curves with recent network tests" width="41%">
</p>

### Twelve ways to read a battery

![Twelve battery styles change color from 84 percent down to 14 percent and back](docs/images/styles.gif)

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
