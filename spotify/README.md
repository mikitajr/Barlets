[Barlets](../README.md) / [Music](../docs/music.md) / Spotify

# Favorites in Spotify

The star belongs to a Spotify desktop session. Browser playback has the usual media controls. Sign in to Spotify itself before using favorites.

## Desktop button

The default path needs no additional login. Barlets checks the title and artists in the playback bar against the selected Windows session. It uses [Windows UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-implementinginvoke) to activate a single explicit **Add to Liked Songs** or **Remove from Liked Songs** button.

Barlets checks the resulting state for a short time. Some client versions expose only a playlist menu after saving. The 0.1.4 preview can check the **Liked Songs** row in that menu when you click Favorites. It looks for the English or Russian control, checks the current track again and stops if the selection is ambiguous. Other playlists are left untouched. A changed track cancels pending feedback.

An unconfirmed result means Spotify did not expose a clear status. Check the track in Spotify before trying again. Background checks never open the playlist menu.

## Keyboard shortcut

The alternative uses [Spotify's Windows shortcut](https://support.spotify.com/us/article/keyboard-shortcuts/) or your own combination. **Find** looks for a shortcut on the favorite control in the current playback bar. If Spotify exposes none, or the hints disagree, enter your binding manually. The client window needs to be available and may come to the foreground.

## Optional account connection

Use this route for add-only behavior. The account flow runs in a separate Rust helper.

1. Create a Spotify application in the [developer dashboard](https://developer.spotify.com/dashboard) and register `http://127.0.0.1:8000/callback` exactly.
2. Enter the public client ID in the Spotify settings in Barlets. A distributor can supply a public ID at build time through `BARLETS_SPOTIFY_CLIENT_ID`. Never enter an application secret.
3. Approve access in the browser. The helper uses PKCE and a one-time state value. It stores the authorization under the current Windows user's DPAPI protection.

The helper requests `user-read-currently-playing` to [match the playing track](https://developer.spotify.com/personal/documentation/web-api/reference/get-the-users-currently-playing-track) and `user-library-modify` to [save it](https://developer.spotify.com/personal/documentation/web-api/reference/save-library-items). It skips mismatched tracks, local files, ads and podcasts. It does not remove existing items.
