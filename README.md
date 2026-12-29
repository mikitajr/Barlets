<p align="center">
  <img src="docs/images/barlets.webp" alt="Barlets" width="100%">
</p>

<h3 align="center">Six small controls for the Windows taskbar</h3>

<p align="center">
  <a href="docs/gallery.md">Explore the interface</a> &nbsp; / &nbsp;
  <a href="https://github.com/mikitajr/Barlets/releases">Releases</a> &nbsp; / &nbsp;
  <a href="docs/performance.md">Performance</a>
</p>

![A playing track, three AI quotas, wireless batteries, download and upload speeds, mixer and microphone](docs/images/taskbar.gif)

Drag each control along the taskbar. Keep music on your second screen, put battery levels next to the clock and show AI limits on both. Each screen remembers its own layout.

### Between tracks

**Music** follows the players you choose. Skip, pause or seek from the taskbar. With [browser music](docs/music.md) enabled, YouTube Music can take over while regular YouTube stays out.

**Mixer and microphone** give you separate volume controls for apps, a quick output picker and a mic mute button.

### Before the next reset

**AI limits** show what you have left. Open the card to compare five-hour and weekly windows and see when each resets. [Supported providers](docs/providers.md)

**Network speed** runs a Cloudflare test on demand. Compare download, upload and jitter with the small graph saved alongside each result.

### Twelve ways to read a battery

![Twelve live battery styles move from 68 percent to a low level and back](docs/images/styles.gif)

Pick a style, then change the icon, outline and percentage for each device. A wired keyboard stays in the device list. [Supported hardware and alerts](docs/devices.md)

---

**Windows 11 x64** &nbsp; / &nbsp; **Native Rust** &nbsp; / &nbsp; **Russian interface**

<details>
<summary>Build locally</summary>

Use Rust MSVC and the Windows SDK.

```powershell
cargo build --release --locked --bin barlets
pwsh -File ./tools/package.ps1
```

The second command builds the installer and portable ZIP in `dist/local`. [Packaging and updates](docs/updates.md)

</details>
