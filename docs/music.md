[Barlets](../README.md) / Music and sound

# Pick the music you want to hear

Open **Player → Sources**. In the 0.1.4 preview, check **All players** or select individual players. Leave only Spotify checked to keep the controls on Spotify while other apps play. In 0.1.3, the **Only** action selects a single source.

<p align="center"><img src="images/sources.png" alt="Music source picker" width="706"></p>

## Desktop players

Barlets looks for known local installations when you open the picker. It also picks up recognized players that publish a [Windows media session](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssession.sourceappusermodelid). Start a portable player and play a song if it is missing from the list.

The recognition list covers Spotify, Yandex Music, Apple Music, YouTube Music desktop clients, SoundCloud, VK Music, Deezer, TIDAL, Amazon Music, AIMP, VLC, foobar2000, Media Player, Screenbox, MusicBee and Winamp. Detection and transport controls depend on the app version and the session it publishes. A detected installation alone cannot supply artwork, a timeline or controls.

Barlets sends controls to the session that supplied the track. The 0.1.4 preview skips stopped sessions and sessions marked as video. When artwork is missing, a recognized source supplies its icon. Use the copy button or `Ctrl+C` in the open player to copy the artist and track name. [Spotify favorites](../spotify/README.md) are specific to the desktop client.

## Music sites

Browser music is off by default. To use it in a Chromium browser such as Brave, Chrome or Edge, install [WebNowPlaying](https://chromewebstore.google.com/detail/webnowplaying/jfakgfcdgpghbbefmdfjkbdlibjgnbli) from the Chrome Web Store. Then enable browser music in Barlets.

1. In the extension, open **Adapters** and choose [Add custom adapter](https://wnp.keifufu.dev/creating-adapters/getting-started). Use the name `Barlets` and port `43187`.
2. In [site settings](https://wnp.keifufu.dev/extension/settings), enable only the music sites you use.
3. Start playback and choose the connected site in Barlets. A website and its desktop app can have different switches.

The adapter accepts YouTube Music, Spotify, Apple Music, SoundCloud, VK, Deezer, Bandcamp, TIDAL and Yandex Music. WebNowPlaying lists [partial support for TIDAL and Yandex Music](https://wnp.keifufu.dev/supported-sites). Regular YouTube, embedded YouTube, video services and unknown players are ignored.

While both the player and browser music are enabled, a Rust worker waits on `127.0.0.1:43187`. It accepts a single WebNowPlaying connection with the Chrome Web Store extension origin. Other extensions, including Firefox builds with different origins, cannot connect. The extension determines which sites send updates. Barlets discards unknown players, keeps music data in memory and uses the cover bytes supplied by the extension. It never requests an artwork URL, reads browser history or scans tab titles.

## Mixer and microphone

The mixer controls the default multimedia output and the [Windows audio sessions](https://learn.microsoft.com/en-us/windows/win32/coreaudio/audio-sessions) on that output. Some apps publish several sessions. Multiple tabs sharing a session have one slider. The mic control toggles the default capture device without opening an audio stream.

In the 0.1.4 preview, turn on **Mixer** or **Microphone** independently in **Display**. Click the mixer icon to open the mixer. Scroll over it to adjust the default output in steps of 1, 2, 5 or 10 percentage points. Choose the wheel step in **Sound**.

Drag the icon right for more volume or left for less. Diagonal drags follow the horizontal direction. A vertical drag starts a separate up/down gesture. The icon shows the confirmed level, with a vertical meter above it until 1.3 seconds after release. These controls work with a locked layout. To move the icon itself, unlock the layout and hold Shift while dragging.

In **Sound**, select the microphone shortcut field and press your preferred combination. Press Esc to cancel or use the clear button to remove it. The shortcut is off by default. Windows checks availability before Barlets releases the previous combination. A short notice shows whether the microphone changed state.

The output picker uses a Windows policy interface that can vary between builds. Barlets checks the resulting endpoint and includes a link to Windows Sound settings. Changing the output leaves the microphone alone.

[Session volume](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-isimpleaudiovolume) covers gain and mute. A per-app equalizer would need access to audio before mixing, such as a [stream effect](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture). Barlets ships without a DSP service, virtual audio device or recording stream.
