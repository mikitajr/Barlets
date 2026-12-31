[Barlets](../README.md) / Battery

# A battery indicator per device

In the 0.1.4 preview, enable the battery indicator in **Taskbar**. Click its preview to pick from twelve styles. The style determines where the percentage appears, if shown. Adjust the icon, weight, spacing and shimmer. Select a device tab to customize that device. Choose **Inherit** to restore the shared look. **Taskbar → Scale** controls the size of all widgets together.

Use **Devices** to rename or hide devices and set their alert thresholds. The Bluetooth switch controls the whole group. Click the row to select individual accessories.

**Taskbar → Indicator color → Dynamic** is the default for new profiles. It follows the remaining percentage. Each percentage has its own shade. Mint shifts to blue, orange and red, with a deeper red below 20%. The light and dark themes use different shades for contrast. Notification thresholds remain independent. Choose **Single color** to return to the saved accent.

![Animated battery layout examples](images/styles.gif)

The taskbar shows wireless devices. Wired devices stay in the list. A USB radio receiver can still report a wireless device. A missing reading stays unknown, and `≈` marks an estimate. A disconnected device can show its last reading and age for up to seven days. Only the latest reading is kept.

## What appears after installation

Barlets starts with an empty inventory. It checks the current PC when the indicator starts, after a device change and when you select **Refresh** in **Devices**. A saved name, old reading or supported model cannot add a device to the list on its own. A receiver can be present while the wireless device is asleep. In that case the card shows the connection state separately from its last known level.

The 0.1.3 device list could show three preset names on a PC with no matching hardware. The 0.1.4 preview checks the connected hardware before displaying a name. A generic keyboard descriptor gets a generic label. No personal device list is distributed with the installer.

## Hardware

- **COMPX mouse receiver** (`373B:11FE`) reports a percentage and charging status. [Protocol notes](https://github.com/S1berla/vxe-r1-pro-max-battery/blob/main/docs/protocol.md)
- **HyperX Cloud Core Wireless** (`0951:173F`) supplies a radio link status and battery voltage. The percentage is estimated. [Device report](https://github.com/LennardKittner/HyperHeadset/issues/59) and [voltage curve reference](https://github.com/davidsantanaalves/HyperBatteryMonitor/blob/e8c324b6aef4b7c5e441b2faf78c210b07048238/Devices/CloudStingerCoreWirelessDevice.cs)
- **WOBKEY Rainy75** (`320F:5055` wired, `320F:5088` receiver) reports a wired connection on the tested USB revision. [Echoed requests](https://github.com/battery-hub/battery-hub/issues/407) are discarded. The wireless query still needs validation with this keyboard unplugged.
- **Bluetooth** accessories with battery readings are included by default in the 0.1.4 preview. Hide individual devices in settings. Barlets reads the [battery property](https://learn.microsoft.com/en-us/windows/win32/properties/props-system-devices-batterylife) of connected accessories when their driver publishes it.

Barlets normally queries known devices about once a minute. Reconnects, wake and a manual refresh can trigger an earlier read. The preview checks the keyboard less often while wired or absent. A detected receiver without a radio link stays on the normal schedule so the keyboard can wake without a USB reconnect.

## Low battery

<img src="images/alert.png" width="326" alt="A sample mouse warning at 12 percent">

Turn on **Low battery** in **Devices** and choose a default threshold. It starts at 20%. Device-specific thresholds take precedence. Choose a screen under **Taskbar → Monitors** and a corner and duration under **General → Notifications**. A preview never counts as a real warning.

Alerts use fresh readings and skip devices known to be charging. After a warning, the level must recover by at least five percentage points above its threshold before a new drop can trigger another. Brief disconnects do not cause duplicate alerts.
