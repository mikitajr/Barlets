[Barlets](../README.md) / Interface

# A closer look

These screenshots use sample tracks, devices and quota readings. [Latest public release](https://github.com/mikitajr/Barlets/releases/latest)

## Preview a single item

Point at an AI profile, device or download to see its card. The card opens immediately. Under **General → Hover delay**, set a delay of up to three seconds in 100 ms steps. Click a taskbar item or its preview card to expand it smoothly into the full panel, and drag any open card or settings window by an empty area to reposition it. Players open on click without a hover preview.

<p align="center">
  <img src="images/glances.png" alt="Hover cards for AI limits, devices and downloads" width="648">
</p>

<details>
<summary>Watch notifications and hover cards in motion</summary>

<p align="center">
  <img src="images/preview-motion.gif" alt="A low battery alert slides up. The preview follows the pointer across two profiles, a mouse and a download." width="520">
</p>

Cards rise from the taskbar and slide back down when dismissed. Move the pointer back during dismissal to keep a card open. Clicking a preview expands it into the full panel over 268 ms. Barlets follows the Windows animation setting.

</details>

## Give each screen a job

On a fresh profile the mixer sits next to the player on the left, and AI limits sit beside batteries on the right. Brightness starts on. Timers, system monitor, microphone, network speed and downloads start hidden. Barlets starts in dark mode and uses your Windows display language. Updates keep your existing layout.

Open **Taskbar** and hover over **Regular** or **Mini** to preview every widget at once. Click once to apply the scale across all monitors. Widgets that you turn on later use the same scale. The microphone can stay on the taskbar even when the mixer is hidden.

If you see **Mixed sizes** after upgrading, Barlets kept your old layout. Selecting a scale replaces earlier size choices for individual widgets, devices and AI services. Your positions, indicator styles and player labels stay in place.

<p align="center">
  <a href="images/display.png">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="images/display.png">
      <img src="images/taskbar-scale.gif" alt="Regular and Mini applied to the entire taskbar" width="706">
    </picture>
  </a>
</p>

The **Tools** button takes you to [brightness, timers and system monitor](tools.md). **Visibility** can show an indicator only when it is useful. Select the current profile to switch layouts or transfer your setup to another PC.

Keep the player on one taskbar and let AI limits follow you across several. In **Taskbar → Monitors**, each row is a control and each column is a screen. Pick any combination, then drag the copies independently. On a two-screen desk there is a shortcut for both.

With Windows Widgets off, you can drag a widget to within four pixels of the left edge of a secondary taskbar at 100% scale. Barlets still leaves room for the clock and other taskbar controls.

<p align="center">
  <img src="images/displays-four.png" alt="Four screens with independent choices for the player, limits, battery, network, audio, downloads and alerts" width="706">
</p>

Barlets takes the layout from Windows Display settings and calls the primary screen **1**. Numbers can differ from Windows. **Left**, **Right**, **Above** and **Below** describe the largest offset between the centers of that screen and the primary one.

Select **Identify** to show the corresponding number and resolution in the upper left of each display for 2.4 seconds. The labels leave keyboard focus and mouse clicks with the apps underneath.

With more screens, use the arrows or scroll to the next group. If none of the selected taskbars is available, a temporary copy appears on the primary taskbar. Reconnect a recognized display to restore its layout. Alerts can follow the cursor.

<details>
<summary>Two-screen layout</summary>
<p align="center">
  <img src="images/displays.png" alt="Player and battery on the second screen, AI limits on both and alerts following the cursor" width="706">
</p>
</details>

## A player that follows your music

Click the player preview on **Taskbar** to open **Player**. Choose **Artist** and **Title** independently. One line sits in the middle. Turn off both to keep the artwork and your chosen buttons.

<p align="center">
  <img src="images/player-buttons.png" alt="Player preview, artist and title switches, transport buttons and button position" width="706">
</p>

Choose **Button position → Left** to put the controls before the cover or **Right** to put them after the text. Scroll to adjust that app's volume or hold **Shift** and scroll to seek. Enable **Show multiple players** to group active sources together with independent controls and wheel volume for each track.

<p align="center">
  <img src="images/player-group.png" alt="Player settings with three independently controlled tracks grouped on one taskbar" width="706">
</p>

Select one player, several or all of them. Desktop apps and your browser appear together as Windows media sessions. The small green bars mark the playing source. [How music sources work](music.md)

<p align="center">
  <img src="images/sources.png" alt="Playback sources for desktop apps and your browser" width="60%">
  <img src="images/player.png" alt="Now playing with artwork, a seek bar and transport controls" width="35%">
</p>

## A link, a preview and a place to find it later

Queue links during a transfer. The progress ring or line stays visible after the card closes. Select the destination folder, install a tool for a specific site or open recent files from [Download history](downloads.md).

<p align="center">
  <img src="images/download.png" alt="Video preview with the completed percentage and transfer speed" width="35%">
  <img src="images/download-history.png" alt="Saved and deleted files in Download history" width="60%">
</p>

## Taskbar indicators

New profiles start with **Appearance → Indicator color → Dynamic**. Batteries and AI quotas change color as their remaining percentage falls. Choose **Single color** to restore your saved accent.

Pick [any widget](tools.md#choose-a-look-for-each-widget) in **Appearance**, or open **AI limit style** or **Battery style** for more options. Try an outline for Codex and a segmented bar for Antigravity. Use a device or service tab to adjust its style, stroke or spacing. **Inherit** restores the shared look for that item. Resetting a gallery leaves the taskbar scale alone.

<p align="center">
  <img src="images/indicators.png" alt="Appearance settings with a color scale and live battery and AI previews" width="48%">
  <img src="images/ai-indicators.png" alt="Twelve AI indicator styles and a choice of layouts for the details card" width="48%">
</p>

## Usage and speed

[Name each profile](providers.md#profiles-on-this-computer) and decide which ones to keep on the taskbar. A clock marks any quota window with more than half remaining in its last day. Run a speed test when you need one and compare earlier results in the same card.

<p align="center">
  <img src="images/limits.png" alt="Remaining limits and reset times for three services" width="48%">
  <img src="images/speed.png" alt="Network test with two graphs and a scrollable history of runs" width="44%">
</p>

## A live view of traffic

Choose between a single icon, the last test in Mbps and current transfers in bytes per second. The live view reads local network counters once per second. It includes local transfers. Only the button in the test window starts a measurement through Cloudflare.

<p align="center">
  <img src="images/network.png" alt="Network display choices and a history of tests with ping, jitter and trend lines" width="706">
</p>

## Your audio mix

Turn down a game while keeping chat audible. Scroll over the mixer icon to change the main output, or scroll over a player to change only that app's [volume](music.md#player-volume). The icon briefly shows the level, with a slim meter above it. Choose the wheel step in **Sound**. Assign a [microphone shortcut](music.md#mixer-and-microphone) in **Shortcuts** to mute yourself with the mixer closed.

<p align="center">
  <img src="images/sound.png" alt="Sound settings with the volume step, active apps filter and current microphone" width="706">
</p>

<p align="center">
  <img src="images/mixer.png" alt="Volume and mute for the active Windows audio sessions" width="46%">
  <img src="images/output.png" alt="Switch the Windows media output between headphones, speakers and a monitor" width="46%">
</p>

## Shortcuts

Open **Shortcuts** to assign keys to a card, settings, microphone mute or the next taskbar profile. All twelve start off. The examples below show an active setup with F8 paused.

<p align="center">
  <img src="images/hotkeys.png" alt="Shortcuts with active, paused and unassigned actions" width="706">
</p>

Select a row and press a combination such as Ctrl + Shift + D. Escape cancels. Switch the row off to release the keys and keep the assignment. Select × to clear it. If the combination is busy, Barlets keeps the previous working shortcut.

The Downloads shortcut fills in a single web link from the clipboard. Review the link and press Enter to start. Other card shortcuts open or close their card. The microphone shortcut changes mute directly.

## One style for each device

Choose a line, dots, a number or one of nine other indicators. Give each device its own style and keep the remaining settings in sync. [Battery readings and notifications](devices.md)

<p align="center">
  <img src="images/charge.png" alt="Battery indicator gallery with icon shapes, weight and spacing" width="60%">
  <img src="images/devices.png" alt="Wireless readings and a wired keyboard in the device list" width="35%">
</p>

## In your language

Barlets follows your Windows display language by default. Choose English, Russian, Ukrainian, Belarusian, Polish, Spanish, German, French, Brazilian Portuguese, Italian, Turkish, Simplified Chinese, Japanese or Korean in **General → Language**. The language changes as soon as you select it.

**Appearance → Icon weight** offers **Regular** and **Thin**. Thin keeps the original stroke width. Both use the same click targets.

<p align="center">
  <img src="images/general.png" alt="General settings with the language, theme, notification options and updates" width="48%">
  <img src="images/language.png" alt="Language picker showing the system default and fourteen languages" width="48%">
</p>

## Updates

Open **General → Updates** in an installed or portable copy. Read [update history](updates.md#update-history) offline. Review an offer yourself or let Barlets install and restart automatically. [How updates work](updates.md)

<p align="center">
  <img src="images/setup.png" alt="Per-user installer with startup and desktop shortcuts initially off" width="39%">
  <img src="images/updates.png" alt="Automatic update settings and release dates for Barlets 0.1.10 and 0.1.9" width="55%">
</p>
