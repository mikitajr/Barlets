[Barlets](../README.md) / Taskbar tools

# Set up your taskbar

Open **Taskbar** to choose widgets, place them on monitors and switch profiles. Open **Appearance** to change how each widget looks. The examples below use sample data rendered by Barlets.

## Set brightness on one screen or several

Scroll over the sun to change brightness on that taskbar's screen by five percentage points. Click it for individual sliders. Turn on **Adjust all displays together** to give every compatible screen the same level with your next adjustment.

<p align="center">
  <img src="images/tools-brightness.png" alt="Two independent brightness sliders and the switch for adjusting both together" width="34%">
  &nbsp;&nbsp;
  <img src="images/tools-look-bright.png" alt="Six brightness icons, a line or ring, and optional percentage" width="57%">
</p>

Brightness starts on for new installations. Existing layouts keep their choices. External monitors may need DDC/CI enabled in the monitor menu. If a display accepts a change but cannot confirm the reading, **≈** marks the requested level and the slider stays available.

### Schedule a change

Open **Brightness → Schedule** and enable the switch. Set the time and level for **Day**, **Evening** and **Night**. Click the hours or minutes to type a time. Select the displays to include, then choose **Apply**.

<p align="center">
  <a href="images/tools-schedule.png">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="images/tools-schedule.png">
      <img src="images/daylight.gif" alt="The selected screen moves between 85%, 50% and 10% while the second stays at 44%" width="860">
    </picture>
  </a>
</p>

The demo skips the hours between events. Each transition plays at its actual speed.

At each local time, Barlets eases from the current level to the new one over **two seconds**. Between events the schedule leaves brightness alone. Manual changes take priority until the next event while Barlets is running. On startup and after sleep, Barlets checks the current period and skips missed events.

Scheduling starts off. It has its own display selection, independent of the switch for adjusting screens together. New displays stay outside the schedule until you select them.

## Choose a look for each widget

In **Appearance**, pick a widget and use its live preview. Try a sun without digits, a ring around a download, or just CPU and memory bars. Each choice stays with that profile. **Reset** in a widget editor restores that widget's appearance.

<p align="center">
  <img src="images/indicators.png" width="48%" alt="Appearance with widget editors, battery and AI galleries and indicator colors">
  <img src="images/tools-look-system.png" width="48%" alt="System monitor showing CPU, RAM and GPU on the taskbar without an extra icon">
</p>

<details>
<summary>Player, timer and download options</summary>

<p align="center">
  <img src="images/tools-look-player.png" width="706" alt="Choose cover art, app logo or a playback symbol">
  <img src="images/tools-look-clock.png" width="48%" alt="Timer icon, time and progress">
  <img src="images/tools-look-download.png" width="48%" alt="Download icon, line or ring and optional percentage">
</p>
</details>

## Put playback controls within reach

Choose **Player → Controls → Button position**. **Left** places the buttons before the cover and keeps them still when the title changes. **Right** puts them after the text. The same choice applies to every player in a group.

<p align="center">
  <img src="images/tools-duo.png" width="380" alt="Controls before the cover and title of each player">
  <br><br>
  <img src="images/tools-duo-right.png" width="380" alt="The same two players with controls after the title">
</p>

Scroll over a player to change its app volume. Hold **Shift** and scroll to seek five seconds per step. A live stream without a seek range ignores the gesture. When the track changes, the cover blends into the next one and the old text fades out before the next title appears.

## Keep a timer in view

**Timers** and **System monitor** start off. Find them under **Taskbar → Tools**. Open a card from this list even when the widget is hidden. Pin a card to keep it visible while working in another app. Drag the header onto another screen or press **Esc** to close.

<p align="center">
  <img src="images/tools-timer.png" alt="Pinned countdown with quick time adjustments" width="31%">
  <img src="images/tools-stopwatch.png" alt="Stopwatch with three lap times" width="31%">
  <img src="images/tools-alarm.png" alt="Repeating alarm set for 08:30" width="31%">
</p>

Click a time field to enter hours, minutes or seconds. Use the wheel for small adjustments. The stopwatch keeps up to 50 laps. The alarm uses local time and can repeat daily. Keep Barlets running to receive alerts on time. If Windows was asleep or Barlets was closed, it checks overdue timers on resume or restart.

## Watch resource use

In **Appearance → System monitor**, choose CPU, RAM or GPU in any combination. The taskbar shows only the selected readings. Turn off **Show percentage** to keep just the labels and bars. Turn off all three readings to choose a single icon instead.

<p align="center">
  <img src="images/tools-system.png" alt="One minute of CPU, memory and GPU activity above the top five apps" width="356">
</p>

**System monitor** shows a minute of CPU, RAM and GPU activity. Open the card to rank the top five apps by CPU or memory and see GPU temperature when available. A dash means that the reading is unavailable. The list of apps is collected only while the details are open.

## Queue the next link

<p align="center">
  <img src="images/tools-quality.png" alt="A new 1080p link above the current transfer and three queued items" width="42%">
  &nbsp;&nbsp;
  <img src="images/tools-limits.png" alt="A hovered AI quota with the recent rate and observed change in the account header" width="46%">
</p>

**Downloads** clears the link field after each submission. One transfer runs at a time, with room for 24 waiting jobs. Use the arrows to change the order. The queue stays active when you close the card. Quit Barlets and the in-memory queue is discarded.

For supported video links, **1080p** is the default upper limit. Choose 720p, 1080p, 1440p, 2160p or **Max** before adding the link. A lower-resolution source keeps its original resolution. Direct files with a single rendition skip the selector.

## See how quickly you are using a quota

Hover over a row in **AI limits** to see a forecast in the account header. A short mark on the bar shows the recent change. A first estimate needs at least three readings over 30 minutes and two distinct drops. Estimates restart when you quit Barlets or a new quota window begins.

**Notify when a limit resets** waits for an updated allowance and a later reset time after the previous deadline. The notification arrives with a fresh reading. Forecasting uses existing readings. [More about AI limits](providers.md)

## Keep a layout for each activity

<p align="center"><img src="images/tools-profiles.png" width="706" alt="Everyday, Work, Gaming and Recording profiles with Export and Import"></p>

Open the current profile in **Taskbar**. **Everyday** keeps your existing layout. **Work** brings together the player, AI limits, batteries and downloads. **Gaming** puts sound and system load within reach. **Recording** hides previews and sensitive details such as account addresses, media titles and filenames in Barlets. Set **Shortcuts → Next profile** to cycle between them.

**Export** saves a portable JSON file with profiles, layout, display assignments, appearance and shortcuts. Account data, device identifiers, local paths and download history stay on this computer. On the other PC, choose **Import**, review the selected profile and shortcut count, then choose **Apply**. **Undo** restores your previous preferences until you restart Barlets.

<p align="center"><img src="images/tools-visibility.png" width="706" alt="Automatic visibility rules for players, microphones, timers and low batteries"></p>

In **Taskbar → Visibility**, choose **Off**, **Always** or **Auto**. Automatic mode follows playback, active timers or a battery threshold. The microphone uses Windows capture-session state and stays visible for five minutes after use. Barlets never opens an audio input stream for this rule. Downloads keeps its button available whenever you enable it.

[Back to Barlets](../README.md)
