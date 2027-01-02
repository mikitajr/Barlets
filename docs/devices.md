[Barlets](../README.md) / Battery

# A battery indicator per device

Enable the battery indicator in **Taskbar**. Open **Appearance → Battery style** to pick from twelve styles. The style determines where the percentage appears, if shown. Adjust the icon, weight, spacing and shimmer. Select a device tab to customize that device. Choose **Inherit** to restore the shared look. **Taskbar → Scale** controls the size of all widgets together.

Use **Devices** to rename or hide devices and set their alert thresholds. The Bluetooth switch controls the whole group. Click the row to select individual accessories.

**Appearance → Indicator color → Dynamic** is the default for new profiles. It follows the remaining percentage. Each percentage has its own shade. Mint shifts to blue, orange and red, with a deeper red below 20%. The light and dark themes use different shades for contrast. Notification thresholds remain independent. Choose **Single color** to return to the saved accent.

![Animated battery layout examples](images/styles.gif)

The taskbar shows wireless devices — including wireless devices plugged into a USB cable whenever they report a live battery level (such as charging over USB). Wired-only connections with no live battery reading stay in the Devices card and settings menu. A USB radio receiver can still report a wireless device, and Barlets automatically merges a wireless receiver with its USB charging cable into a single device entry when the cable is connected. A missing reading stays unknown, and `≈` marks an estimate. A disconnected device can show its last reading and age for up to seven days. Only the latest reading is kept.

In **Appearance → Device icons**, pick a different shape for each type of device. The preview uses the same stroke weight as the taskbar. In **Taskbar → Visibility**, set Battery to **Auto** to show only devices below the chosen charge threshold or at that level.

<p align="center">
  <img src="images/tools-charge-mice.png" width="706" alt="Twelve mouse icons and the Regular and Thin stroke options">
</p>

## What appears after installation

Barlets starts with an empty inventory. It checks the current PC when the indicator starts, after a device change and when you select **Refresh** in **Devices**. A saved name, old reading or supported model cannot add a device to the list on its own. A receiver can be present while the wireless device is asleep. In that case the card shows the connection state separately from its last known level.

Barlets checks connected hardware before displaying a name. Generic radio descriptors keep generic labels, and purely wired peripherals without battery telemetry are not listed. No personal device list is distributed with the installer.

## Hardware

Barlets uses a native Win32 read-only battery engine (no background helpers or subprocesses) covering:

- **Multi-vendor HID & 2.4 GHz receivers / USB cables**: Logitech HID++ 2.0 / 1.0 (including Lightspeed and Bolt multi-slot receivers), Razer (mice, keyboards, headsets, docks), COMPX / ATK / VXE / MADLIONS / Kysona / Pulsar / Scyrox / Dareu / VGN, SteelSeries, Corsair, HyperX (including Cloud Core Wireless voltage curve and Instant Pair), ASUS ROG (including Omni / SpeedNova), WOBKEY Rainy75 & EVision / Sonix / Akko / CHERRY, SinoWealth (Glorious, LAMZU, WLmouse, Attack Shark), Beken, MCHOSE, RAWM, Rapoo, YJX, GearHub, ZOWIE, Turtle Beach, Audeze, Sony INZONE & PULSE 3D, plus 530+ declarative HID profiles derived from [Battery Hub](https://github.com/battery-hub/battery-hub) (MIT).
- **Game controllers**: PlayStation DualSense / DualSense Edge / DualShock 4, Nintendo Switch Pro / Joy-Con, Flydigi, 8BitDo, GameSir, Steam Controller, NVIDIA SHIELD, Amazon Luna, SInput, and wireless Xbox / XInput controllers (`xinput1_4.dll`).
- **Standard HID Power / Battery Strength** (`0x06:0x20`, `0x85:0x66`) fallback for devices whose report descriptor declares battery usages.
- **Bluetooth**: reads the Windows [battery property](https://learn.microsoft.com/en-us/windows/win32/properties/props-system-devices-batterylife) of connected accessories and deduplicates devices already read over HID by Windows PnP `ContainerId`.

Barlets normally queries known devices about once a minute. Reconnects, wake and a manual refresh can trigger an earlier read. Barlets checks the keyboard less often while wired without telemetry or absent. A detected receiver without a radio link stays on the normal schedule so the device can wake without a USB reconnect.

## Low battery

<img src="images/alert.png" width="326" alt="A sample mouse warning at 12 percent">

Turn on **Low battery** in **Devices** and choose a default threshold. It starts at 20%. Device-specific thresholds take precedence. Choose a screen under **Taskbar → Monitors** and a corner and duration under **General → Notifications**. A preview never counts as a real warning.

Alerts use fresh readings and skip devices known to be charging. After a warning, the level must recover by at least five percentage points above its threshold before a new drop can trigger another. Brief disconnects do not cause duplicate alerts.
