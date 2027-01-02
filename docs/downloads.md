[Barlets](../README.md) / Downloads

# Follow a download from the taskbar

Turn on Downloads in **Taskbar** or assign a [shortcut](gallery.md#shortcuts). Open Downloads, paste a link and press Enter. The input clears so you can paste the next link. Close the card and follow progress on the taskbar. In **Appearance → Downloads**, choose an icon, a line or ring and an optional percentage.

<p align="center">
  <img src="images/link.png" alt="A video link in the Downloads card" width="43%">
  &nbsp;&nbsp;
  <img src="images/download.png" alt="Video thumbnail, download speed and progress" width="43%">
</p>

The shortcut opens the card and reads the clipboard once. A single HTTP or HTTPS link goes into the field. Plain text, multiple links and addresses with embedded credentials are ignored. Typing in the field takes priority over a late clipboard reply. A download still needs confirmation.

When the source omits the file size, Barlets shows the bytes received. In a gallery, the ring accounts for completed items and progress through the current file. A check mark means the files are ready.

### Queue and video quality

Keep one download running and up to 24 links waiting. Use the arrows to move a waiting item or remove it with ×. Each item keeps its own choices. Closing the card leaves the queue running. Quitting Barlets discards waiting links.

Where the source offers multiple video streams, choose **720p**, **1080p**, **1440p**, **2160p** or **Max**. The default ceiling is **1080p**. Barlets chooses an available stream and keeps its native resolution. A direct file has no quality picker.

<p align="center"><img src="images/tools-quality.png" width="370" alt="Choosing 1080p for the next download while one runs and three wait"></p>

### Save a file or a whole gallery

Select a local folder under **Settings → Downloads**. The default is your Windows Downloads folder. Select **All files** to keep a collection together or **First file** for a single item. A name already in use gets a number. Existing files are left untouched.

<p align="center">
  <img src="images/download-settings.png" alt="Downloads settings with gallery options, proxy, tool status and history" width="706">
</p>

Barlets handles direct HTTP and HTTPS files in Rust, including media, documents and archives. It can also read public pages with a media URL or download link, galleries of up to 100 items and finite, unencrypted HLS recordings with audio and video together.

Built-in sources include Wikimedia Commons, Internet Archive, NASA Images and compatible PeerTube servers, along with supported public posts on Telegram, Bluesky and selected Mastodon servers.

### Optional tools

There is a separate **Install** button for each missing tool. Barlets checks the size and SHA-256 of the selected Windows executable before saving it under `%LOCALAPPDATA%\Barlets\tools`. A compatible copy in a recognized installation directory on your PATH also works. The installer leaves PATH and existing copies alone.

- [yt-dlp](https://github.com/yt-dlp/yt-dlp) can locate individual videos on YouTube, TikTok, Instagram Reels, X, VK and Vimeo. A SoundCloud track needs a downloadable original.
- [gallery-dl](https://github.com/mikf/gallery-dl) can locate images in posts on Instagram, TikTok, Pinterest, X, Imgur and Reddit.

When both tools have new releases, choose **Update all** or press both **Update** buttons. Barlets processes the requests in order. You can close the window and come back later.

<p align="center"><img src="images/tools-updates.png" width="706" alt="Tool versions with separate Update buttons and Update all"></p>

A tool runs for the selected link and returns media locations. Barlets downloads the files, reports progress and combines compatible H.264 and AAC tracks into a single MP4 without re-encoding. The app package contains no Python runtime, FFmpeg or third-party download executables.

Availability varies by post, region and tool version. A player, cover image or public page alone does not guarantee a downloadable file. Barlets skips protected streams and live broadcasts. It does not import cookies, browser profiles or tool configuration. Use links you have permission to save.

### Pause, retry and switch networks

You can pause an active transfer. After an interruption, a server that supports byte ranges and a stable file identifier can serve only the missing bytes. Barlets checks the range, size and version before appending. Retrying a gallery in the same session skips files already saved. Clearing the link or quitting Barlets discards that retry list.

The optional HTTP proxy accepts a host and port without credentials, for example `http://127.0.0.1:8080`. It applies to downloads and tool installation. Use a proxy you trust to resolve destinations. A failed proxy connection stops the request. Your system network settings, update checks, speed tests and AI refreshes stay separate.

### Find a file later

<p align="center">
  <img src="images/download-history.png" alt="Download history with file status and actions to open files or find them in Explorer" width="706">
</p>

**Download history** keeps up to 100 recent results locally. Open a supported file or select it in Explorer. Barlets checks the saved location when you view the list. A file moved elsewhere can appear as **Deleted**. Supported local videos get a thumbnail while Windows can provide one.

History contains file names, local paths for completed files, sizes, times and results. Links, previews and proxy details stay out of the history file. Turn off **Save download history** to stop recording future results. **Clear history** keeps the files on disk.
