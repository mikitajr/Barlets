[Barlets](../README.md) / Music and sound

# Pick the music you want to hear

Open **Player → Sources**. Check **All players** or select individual players. Leave only Spotify checked to keep the controls on Spotify while other apps play.

<p align="center"><img src="images/sources.png" alt="Music source picker" width="706"></p>

## Multiple players

Turn on **Player → Show multiple players** to keep Spotify, Apple Music and a browser together. The switch starts off. With two or more eligible sessions, you can pause each track independently, scroll over a player to adjust its volume and click its cover for full controls. Drag the group as one widget. Pausing a track keeps its place.

The group fits up to eight sessions. On a crowded taskbar, covers take priority over titles and buttons. **Show progress bar on taskbar** puts a short line under each cover when the source reports a duration. Click a player to open its card with elapsed and total time. Hovering leaves the card closed. The open card supports seeking when the source allows it, and scrubbing holds the chosen position while waiting for the playback app.

**Browser** in Sources refers to the media session Windows publishes for your browser (Brave, Chrome, Edge, Firefox, Opera, Opera GX, Vivaldi, Yandex Browser or Zen). It works out of the box in both single-player and multiple-player modes without any browser extension. Windows identifies the browser rather than individual sites.

## Desktop players

Barlets looks for known local installations when you open the picker. It also picks up recognized players that publish a [Windows media session](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssession.sourceappusermodelid). Start a portable player and play a song if it is missing from the list.

The recognition list covers Spotify, Yandex Music, Apple Music, YouTube Music desktop clients, SoundCloud, VK Music, Deezer, TIDAL, Amazon Music, AIMP, VLC, foobar2000, Media Player, Screenbox, MusicBee and Winamp. Detection and transport controls depend on the app version and the session it publishes. A detected installation alone cannot supply artwork, a timeline or controls.

Barlets sends controls to the session that supplied the track. Barlets skips stopped sessions and ignores video from desktop music players. When artwork is missing, a recognized source supplies its icon. Use the copy button or `Ctrl+C` in the open player to copy the artist and track name.

## Player text and buttons

Open **Player** or click the player preview in **Taskbar**. **Title** and **Artist** control the labels. Two lines share a left edge. One line is centered vertically. Turn both off to keep just the artwork and your chosen buttons. **Taskbar → Scale → Mini** shrinks the artwork, labels and buttons while keeping your choices.

In **Player → Controls**, **Left** keeps the buttons before the cover as the title changes. Choose **Right** to place them after the text. The same choice applies to grouped players.

<p align="center">
  <img src="images/tools-duo.png" alt="Buttons before each cover" width="380">
  <br><br>
  <img src="images/tools-duo-right.png" alt="Buttons after each title" width="380">
</p>

In **Layout & effects**, **Dynamic player width** fits the visible text to the selected maximum. With fixed width, a single line gets the same space as two lines. The gap slider appears only when dynamic width, text and at least one button are active.

Choose previous, play or pause, and next independently. Switching labels preserves those choices. Under **Appearance → Player**, choose cover art, the source logo or a fixed icon. A new track fades into view.

<p align="center"><img src="images/player-look.png" alt="Player layout with a width limit, button gap and visual effects" width="706"></p>

Hold **Shift** and scroll over the player to seek five seconds per wheel step. Each player in a group has its own timeline. Streams without a seek range ignore the gesture.

## Player volume

Scroll the mouse wheel over a taskbar player or its open card to change only that app's volume, even inside a group. The volume number and bar temporarily replace the cover. Master output stays on the [mixer](#mixer-and-microphone) and uses the wheel step chosen in **Sound**.

Windows **Browser** players adjust the browser application's Windows audio session. When Barlets cannot match a player to a single audio session, scrolling makes no change and never falls back to master output.

## Peak meters

**Silk**, **Prism** and **Beat** respond to per-player audio peak levels when a single matching Windows session is available, and follow playback state otherwise. Motion stops when playback is paused or when Windows animations are turned off.

For Windows sessions, Barlets reads one scalar level through [GetPeakValue](https://learn.microsoft.com/en-us/windows/win32/api/endpointvolume/nf-endpointvolume-iaudiometerinformation-getpeakvalue) on active visible frames roughly every 64 ms. It opens no recording stream and performs no sampling while paused, hidden or idle.

## Mixer and microphone

The mixer controls the default multimedia output and the [Windows audio sessions](https://learn.microsoft.com/en-us/windows/win32/coreaudio/audio-sessions) on that output. Some apps publish several sessions. Multiple tabs sharing a session have one slider. The mic control toggles the default capture device without opening an audio stream.

Turn on **Mixer**, **Speaker** or **Microphone** independently in **Taskbar**. Choose **Visibility → Microphone → Auto** to keep the mic visible during use and for five minutes afterward. Click the mixer icon to open the mixer. Scroll over it to adjust the default output in steps of 1, 2, 5 or 10 percentage points. Choose the wheel step in **Sound**.

The icon changes to a number as you scroll. A slim meter fades in above it and fades out after the last step. Scrolling still works when the layout is locked. Drag an unlocked mixer icon to move it. Hold Shift to skip snapping.

In [Shortcuts](gallery.md#shortcuts), select the microphone shortcut field and press your preferred combination. Press Esc to cancel or use the clear button to remove it. The shortcut is off by default. Windows checks availability before Barlets releases the previous combination. A short notice shows whether the microphone changed state.

The output picker uses a Windows policy interface that can vary between builds. Barlets checks the resulting endpoint and includes a link to Windows Sound settings. Changing the output leaves the microphone alone.

[Session volume](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-isimpleaudiovolume) covers gain and mute. A per-app equalizer would need access to audio before mixing, such as a [stream effect](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture). Barlets ships without a DSP service, virtual audio device or recording stream.
