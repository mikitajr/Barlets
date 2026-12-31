[Barlets](../README.md) / Music and sound

# Pick the music you want to hear

Open **Player → Sources**. Check **All players** or select individual players. Leave only Spotify checked to keep the controls on Spotify while other apps play.

<p align="center"><img src="images/sources.png" alt="Music source picker" width="706"></p>

## Multiple players

Turn on **Player → Show multiple players** to keep Spotify, Apple Music and a browser together. The switch starts off. With two or more eligible sessions, you can pause each track independently, scroll over a player to adjust its volume and click its cover for full controls. Drag the group as one widget. Pausing a track keeps its place.

The group fits up to eight sessions. On a crowded taskbar, covers take priority over titles and buttons. **Show progress bar on taskbar** puts a short line under each cover when the source reports a duration. Click a player to open its card with elapsed and total time. Hovering leaves the card closed. The open card supports seeking when the source allows it, and scrubbing holds the chosen position while waiting for the playback app.

**Browser** in Sources refers to the media session Windows publishes for the browser. It appears in multiple-player mode and can include a video. Windows does not identify the website. For music sites only, uncheck **Browser** and select individual [music sites](#music-sites) through the extension.

## Desktop players

Barlets looks for known local installations when you open the picker. It also picks up recognized players that publish a [Windows media session](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssession.sourceappusermodelid). Start a portable player and play a song if it is missing from the list.

The recognition list covers Spotify, Yandex Music, Apple Music, YouTube Music desktop clients, SoundCloud, VK Music, Deezer, TIDAL, Amazon Music, AIMP, VLC, foobar2000, Media Player, Screenbox, MusicBee and Winamp. Detection and transport controls depend on the app version and the session it publishes. A detected installation alone cannot supply artwork, a timeline or controls.

Barlets sends controls to the session that supplied the track. Barlets skips stopped sessions and ignores video from desktop music players. When artwork is missing, a recognized source supplies its icon. Use the copy button or `Ctrl+C` in the open player to copy the artist and track name.

## Player text and buttons

Open **Player** or click the player preview in **Taskbar**. **Title** and **Artist** control the labels. Two lines share a left edge. One line is centered vertically. Turn both off to keep just the artwork and your chosen buttons. **Taskbar → Scale → Mini** shrinks the artwork, labels and buttons while keeping your choices.

**Dynamic player width** fits the visible text to the selected maximum. With fixed width, a single line gets the same space as two lines. The gap slider appears only when dynamic width, text and at least one button are active.

Choose previous, play or pause, next and favorites independently. Switching labels preserves those choices. Favorites are available for the Spotify desktop app.

<p align="center"><img src="images/player-buttons.png" alt="Player settings with individual transport buttons, dynamic width and visual effects" width="706"></p>

## Player volume

Scroll the mouse wheel over a taskbar player or its open card to change only that app's volume, even inside a group. The volume number and bar temporarily replace the cover. Master output stays on the [mixer](#mixer-and-microphone) and uses the wheel step chosen in **Sound**.

Connected [music sites](#music-sites) that support volume control receive commands addressed only to their playback tab. Windows **Browser** players adjust the browser application's Windows audio session. When Barlets cannot match a player to a single audio session or supported tab control, scrolling makes no change and never falls back to master output.

## Peak meters

**Beat**, **Wave**, **Flow** and **Dots** respond to per-player audio peak levels when a single matching Windows session is available, and follow playback state otherwise. Motion stops when playback is paused or when Windows animations are turned off.

For Windows sessions, Barlets reads one scalar level through [GetPeakValue](https://learn.microsoft.com/en-us/windows/win32/api/endpointvolume/nf-endpointvolume-iaudiometerinformation-getpeakvalue) on active visible frames roughly every 64 ms. It opens no recording stream and performs no sampling while paused, hidden or idle. Browser playback metadata and per-site capabilities follow [WebNowPlaying-Library](https://github.com/keifufu/WebNowPlaying-Library) support.

## Spotify favorites

Sign in to the Spotify desktop app and start a song. Click the star to save it to **Liked Songs**. A filled star means Barlets verified the song is saved. Click the filled star to remove it. There is no separate Barlets login, API key or background helper.

Barlets checks the active Windows media session and matches the title and artist in Spotify’s playback bar. It uses [Windows UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-client-controlpatterninterfaces) to operate the matching control. On some versions the playlist menu briefly opens so Barlets can read the **Liked Songs** checkbox. If Spotify omits the standard toggle state, Barlets can read the same checkbox through [ARIA properties](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-automation-element-propids) or Microsoft Active Accessibility. Conflicting readings, a playlist icon or a notification alone cannot confirm a save.

If the button exposes no usable action, Barlets can use a shortcut explicitly reported by Spotify before any change has been attempted. It never guesses a default or sends a combination assigned to an active Barlets shortcut. If a change cannot be verified, the next click only checks the song and leaves the player card closed. A delayed reply from a previous check cannot alter a subsequent command. You can also check the song directly in Spotify.

Clicking the star can briefly restore a minimized Spotify window so Barlets can read the updated controls. If you switch to Spotify and interact with it during the check, Barlets leaves the window open. Ordinary track changes never restore it.

Barlets recognizes English and Russian player controls. Some Spotify versions and other interface languages hide the controls needed for verification. Favorites work only in the desktop app.

## Music sites

Site detection is off by default. To use it in a Chromium browser such as Brave, Chrome or Edge, install [WebNowPlaying](https://chromewebstore.google.com/detail/webnowplaying/jfakgfcdgpghbbefmdfjkbdlibjgnbli) from the Chrome Web Store. Then enable browser music in Barlets.

1. In the extension, open **Adapters** and choose [Add custom adapter](https://wnp.keifufu.dev/creating-adapters/getting-started). Use the name `Barlets` and port `43187`.
2. In [site settings](https://wnp.keifufu.dev/extension/settings), enable only the music sites you use.
3. Start playback and choose the connected site in Barlets. A website and its desktop app can have different switches.

The adapter accepts YouTube Music, Spotify, Apple Music, SoundCloud, VK, Deezer, Bandcamp, TIDAL and Yandex Music. WebNowPlaying lists [partial support for TIDAL and Yandex Music](https://wnp.keifufu.dev/supported-sites). This adapter ignores regular YouTube, embedded YouTube, video services and unknown players.

While both the player and browser music are enabled, a Rust worker waits on `127.0.0.1:43187`. It accepts a single WebNowPlaying connection with the Chrome Web Store extension origin. Other extensions, including Firefox builds with different origins, cannot connect. The extension determines which sites send updates. Barlets discards unknown players, keeps music data in memory and uses the cover bytes supplied by the extension. It never requests an artwork URL, reads browser history or scans tab titles.

## Mixer and microphone

The mixer controls the default multimedia output and the [Windows audio sessions](https://learn.microsoft.com/en-us/windows/win32/coreaudio/audio-sessions) on that output. Some apps publish several sessions. Multiple tabs sharing a session have one slider. The mic control toggles the default capture device without opening an audio stream.

Turn on **Mixer** or **Microphone** independently in **Taskbar**. Click the mixer icon to open the mixer. Scroll over it to adjust the default output in steps of 1, 2, 5 or 10 percentage points. Choose the wheel step in **Sound**.

The icon changes to a number as you scroll. A slim meter fades in above it and fades out after the last step. Scrolling still works when the layout is locked. Drag an unlocked mixer icon to move it. Hold Shift to skip snapping.

In [Shortcuts](gallery.md#shortcuts), select the microphone shortcut field and press your preferred combination. Press Esc to cancel or use the clear button to remove it. The shortcut is off by default. Windows checks availability before Barlets releases the previous combination. A short notice shows whether the microphone changed state.

The output picker uses a Windows policy interface that can vary between builds. Barlets checks the resulting endpoint and includes a link to Windows Sound settings. Changing the output leaves the microphone alone.

[Session volume](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-isimpleaudiovolume) covers gain and mute. A per-app equalizer would need access to audio before mixing, such as a [stream effect](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture). Barlets ships without a DSP service, virtual audio device or recording stream.
