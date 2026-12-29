[Barlets](../README.md) / Battery

# A battery indicator per device

Choose one of twelve starting styles, then adjust the percentage, outline, icon, scale, stroke and spacing. A device inherits every field you have left untouched. Reset a device to restore the shared look.

![Animated battery layout examples](images/styles.gif)

The taskbar shows wireless devices. Wired devices stay in the list. A USB radio receiver can still report a wireless device. A missing reading stays unknown, and `≈` marks an estimate. A disconnected device can show its last reading and age for up to seven days. Only the latest reading is kept.

## Hardware

- **COMPX mouse receiver** (`373B:11FE`) reports a percentage and charging status. [Protocol notes](https://github.com/S1berla/vxe-r1-pro-max-battery/blob/main/docs/protocol.md)
- **HyperX Cloud Core Wireless** (`0951:173F`) supplies a radio link status and battery voltage. The percentage is estimated. [Device report](https://github.com/LennardKittner/HyperHeadset/issues/59) and [voltage curve reference](https://github.com/davidsantanaalves/HyperBatteryMonitor/blob/e8c324b6aef4b7c5e441b2faf78c210b07048238/Devices/CloudStingerCoreWirelessDevice.cs)
- **WOBKEY Rainy75** (`320F:5055` wired, `320F:5088` receiver) reports a wired connection on the tested USB revision. [Echoed requests](https://github.com/battery-hub/battery-hub/issues/407) are discarded. The wireless query still needs validation with this keyboard unplugged.
- **Bluetooth** is optional. Barlets reads the [battery property](https://learn.microsoft.com/en-us/windows/win32/properties/props-system-devices-batterylife) of connected accessories when their driver publishes it.

Barlets queries known devices about once a minute, or once every three minutes with energy saving enabled. Reconnects, wake and a manual refresh can trigger an earlier read. Repeated failures on the keyboard slow subsequent attempts.

## Low battery

<img src="images/alert.png" width="326" alt="A sample mouse warning at 12 percent">

Choose the screen, corner and duration. The default is eight seconds in the lower right, with a threshold of 20%. Device-specific thresholds take precedence. A preview never counts as a real warning.

Alerts use fresh readings and skip devices known to be charging. After a warning, the level must recover by at least five percentage points above its threshold before a new drop can trigger another. Brief disconnects do not cause duplicate alerts.
