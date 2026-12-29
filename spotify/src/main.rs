//! Optional Spotify Personal utility. No process or network activity until an explicit action.
use oauth2::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, CsrfToken, PkceCodeChallenge, RedirectUrl,
    RefreshToken, Scope, TokenResponse, TokenUrl,
    basic::BasicClient,
    reqwest::{self, blocking::Client},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};
use zeroize::{Zeroize, Zeroizing};
const MAX: u64 = 128 * 1024;
const TOKEN: &str = "https://accounts.spotify.com/api/token";
const PLAYER: &str = "https://api.spotify.com/v1/me/player/currently-playing";
const LIBRARY: &str = "https://api.spotify.com/v1/me/library";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Config = 2,
    Connect = 3,
    Unmatched = 4,
    Remote = 5,
    Slow = 6,
    Denied = 7,
}
type Result<T> = std::result::Result<T, Fault>;
fn valid_client_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit())
}

fn callback(line: &str, state: &str) -> Result<String> {
    let query = line
        .strip_prefix("GET /callback?")
        .and_then(|s| s.strip_suffix(" HTTP/1.1"))
        .ok_or(Fault::Connect)?;
    if state.is_empty() || query.contains([' ', '#', '\r', '\n']) {
        return Err(Fault::Connect);
    }
    let mut code = None;
    let mut matched = false;
    let mut denied = false;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "state" if !matched && value == state => matched = true,
            "code"
                if code.is_none() && !value.is_empty() && !value.chars().any(char::is_control) =>
            {
                code = Some(value.into_owned())
            }
            "error" if !denied && value == "access_denied" => denied = true,
            "code" | "state" | "error" => return Err(Fault::Connect),
            _ => {}
        }
    }
    if denied {
        return Err(if matched && code.is_none() {
            Fault::Denied
        } else {
            Fault::Connect
        });
    }
    code.filter(|_| matched).ok_or(Fault::Connect)
}

/// Only the remote URI from Spotify may be used for a save. The two Windows strings are
/// local consistency checks. Never search the catalogue or accept a caller-supplied URI.
fn save_uri(track: &Value, title: &str, artist: &str) -> Result<String> {
    let item = &track["item"];
    if title.trim().is_empty()
        || artist.trim().is_empty()
        || track["currently_playing_type"] != "track"
        || item["type"] != "track"
        || item["is_local"] != false
        || item["name"].as_str() != Some(title)
    {
        return Err(Fault::Unmatched);
    }
    let artists: Vec<_> = item["artists"]
        .as_array()
        .ok_or(Fault::Unmatched)?
        .iter()
        .map(|a| {
            a["name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or(Fault::Unmatched)
        })
        .collect::<Result<_>>()?;
    if artist != artists.join(", ") && artist != artists.join("; ") {
        return Err(Fault::Unmatched);
    }
    let uri = item["uri"].as_str().ok_or(Fault::Unmatched)?;
    uri.strip_prefix("spotify:track:")
        .filter(|s| s.len() == 22 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .ok_or(Fault::Unmatched)?;
    Ok(uri.to_owned())
}
fn protect(input: &[u8], seal: bool) -> Result<Vec<u8>> {
    if input.is_empty() || input.len() as u64 > MAX {
        return Err(Fault::Config);
    }
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI reads our input during this call. The default scope is the current Windows user.
    // The returned allocation is owned by us until LocalFree, including on decryption.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &data,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &data,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(Fault::Config);
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let value = bytes.to_vec();
        bytes.zeroize();
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}
fn read_bounded(source: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    source
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Fault::Remote)?;
    if bytes.len() as u64 > MAX {
        return Err(Fault::Remote);
    }
    Ok(bytes)
}
fn path() -> Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(Fault::Config)?;
    Ok(base.join("Barlets").join("spotify.dpapi"))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Deserialize, Serialize)]
struct Grant {
    client: String,
    access: String,
    refresh: String,
    expires: u64,
}
impl Drop for Grant {
    fn drop(&mut self) {
        self.refresh.zeroize();
        self.access.zeroize()
    }
}
impl Grant {
    fn load() -> Result<Self> {
        let file = fs::File::open(path()?).map_err(|_| Fault::Config)?;
        let clear = Zeroizing::new(protect(&read_bounded(file)?, false)?);
        let grant: Self = serde_json::from_slice(&clear).map_err(|_| Fault::Config)?;
        if !valid_client_id(&grant.client) || grant.refresh.is_empty() || grant.access.is_empty() {
            return Err(Fault::Config);
        }
        Ok(grant)
    }
    fn store(&self) -> Result<()> {
        let clear = Zeroizing::new(serde_json::to_vec(self).map_err(|_| Fault::Config)?);
        let sealed = protect(&clear, true)?;
        let dest = path()?;
        fs::create_dir_all(dest.parent().ok_or(Fault::Config)?).map_err(|_| Fault::Config)?;
        let tmp = dest.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|_| Fault::Config)?;
        let written = file
            .write_all(&sealed)
            .and_then(|_| file.sync_all())
            .is_ok();
        drop(file);
        let wide = |p: &std::path::Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        // Both NUL-terminated paths are in the same per-user directory. Only ciphertext lands on disk.
        if written
            && unsafe {
                MoveFileExW(
                    wide(&tmp).as_ptr(),
                    wide(&dest).as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } != 0
        {
            return Ok(());
        }
        let _ = fs::remove_file(tmp);
        Err(Fault::Config)
    }
    fn renew(&mut self, http: &Client) -> Result<()> {
        let app = BasicClient::new(ClientId::new(self.client.clone()))
            .set_auth_type(AuthType::RequestBody)
            .set_token_uri(TokenUrl::new(TOKEN.to_owned()).map_err(|_| Fault::Config)?);
        let response = app
            .exchange_refresh_token(&RefreshToken::new(self.refresh.clone()))
            .request(http)
            .map_err(|_| Fault::Connect)?;
        self.access.zeroize();
        self.access = response.access_token().secret().clone();
        if let Some(next) = response.refresh_token() {
            self.refresh.zeroize();
            self.refresh = next.secret().clone();
        }
        self.expires = now().saturating_add(response.expires_in().unwrap_or_default().as_secs());
        self.store()
    }
}

// The listener is created solely by "connect", before opening the browser. The random
// port is bound only on loopback. A stray request must not consume the real callback.
fn wait_for_code(listener: TcpListener, state: &str) -> Result<String> {
    listener.set_nonblocking(true).map_err(|_| Fault::Connect)?;
    let address = listener
        .local_addr()
        .map_err(|_| Fault::Connect)?
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        let (mut socket, peer) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            Err(_) => return Err(Fault::Connect),
        };
        if !peer.ip().is_loopback() {
            continue;
        }
        let timeout = Some(Duration::from_secs(2));
        if socket.set_nonblocking(false).is_err()
            || socket.set_read_timeout(timeout).is_err()
            || socket.set_write_timeout(timeout).is_err()
        {
            continue;
        }
        let mut reader = BufReader::new((&socket).take(16 * 1024));
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let result = callback(line.trim_end_matches(['\r', '\n']), state);
        let mut host = false;
        let mut complete = false;
        while Instant::now() < deadline {
            line.clear();
            if !matches!(reader.read_line(&mut line),Ok(n) if n>0) {
                break;
            }
            if line == "\r\n" {
                complete = true;
                break;
            }
            if let Some((name, v)) = line.split_once(':')
                && name.eq_ignore_ascii_case("host")
            {
                if host || v.trim() != address {
                    host = false;
                    break;
                }
                host = true;
            }
        }
        let good = complete && host && (result.is_ok() || result == Err(Fault::Denied));
        let (status, message) = if good && result == Err(Fault::Denied) {
            (
                "200 OK",
                "Spotify connection cancelled. You can close this tab.",
            )
        } else if good {
            (
                "200 OK",
                "Return to Barlets to finish connecting. You can close this tab.",
            )
        } else {
            ("400 Bad Request", "Authorization was not completed.")
        };
        let _ = write!(
            socket,
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{message}",
            message.len()
        );
        if good {
            return result;
        }
    }
    Err(Fault::Connect)
}
fn http() -> Result<Client> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| Fault::Remote)
}
fn connect(client: &str) -> Result<()> {
    if !valid_client_id(client) {
        return Err(Fault::Config);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| Fault::Connect)?;
    let address = listener.local_addr().map_err(|_| Fault::Connect)?;
    let app = BasicClient::new(ClientId::new(client.into()))
        .set_auth_type(AuthType::RequestBody)
        .set_auth_uri(
            AuthUrl::new("https://accounts.spotify.com/authorize".into())
                .map_err(|_| Fault::Config)?,
        )
        .set_token_uri(TokenUrl::new(TOKEN.to_owned()).map_err(|_| Fault::Config)?)
        .set_redirect_uri(
            RedirectUrl::new(format!("http://{address}/callback")).map_err(|_| Fault::Config)?,
        );
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state) = app
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("user-read-currently-playing".into()))
        .add_scope(Scope::new("user-library-modify".into()))
        .set_pkce_challenge(challenge)
        .url();
    let auth: Vec<u16> = url.as_str().encode_utf16().chain([0]).collect();
    // Display the Spotify authorization request in the user's default browser.
    let launched = unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            auth.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if launched as isize <= 32 {
        return Err(Fault::Connect);
    }
    let code = wait_for_code(listener, state.secret())?;
    let response = app
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(verifier)
        .request(&http()?)
        .map_err(|_| Fault::Connect)?;
    let grant = Grant {
        client: client.into(),
        access: response.access_token().secret().clone(),
        refresh: response
            .refresh_token()
            .ok_or(Fault::Connect)?
            .secret()
            .clone(),
        expires: now().saturating_add(response.expires_in().unwrap_or_default().as_secs()),
    };
    grant.store()?;
    println!("Spotify connected. To remove local access, run barlets-spotify disconnect.");
    Ok(())
}
fn response_status(status: u16, saving: bool) -> Result<()> {
    match status {
        200 => Ok(()),
        204 if saving => Ok(()),
        204 => Err(Fault::Unmatched),
        401 | 403 => Err(Fault::Connect),
        429 => Err(Fault::Slow),
        _ => Err(Fault::Remote),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    title: String,
    artist: String,
}
fn save() -> Result<()> {
    let request: Selection =
        serde_json::from_slice(&read_bounded(io::stdin().lock())?).map_err(|_| Fault::Unmatched)?;
    if request.title.trim().is_empty() || request.artist.trim().is_empty() {
        return Err(Fault::Unmatched);
    }
    let mut grant = Grant::load()?;
    let http = http()?;
    if grant.expires <= now().saturating_add(60) {
        grant.renew(&http)?;
    }
    let current = http
        .get(PLAYER)
        .bearer_auth(&grant.access)
        .send()
        .map_err(|_| Fault::Remote)?;
    response_status(current.status().as_u16(), false)?;
    let payload: Value =
        serde_json::from_slice(&read_bounded(current)?).map_err(|_| Fault::Remote)?;
    let uri = save_uri(&payload, &request.title, &request.artist)?;
    let saved = http
        .put(LIBRARY)
        .bearer_auth(&grant.access)
        .query(&[("uris", uri)])
        .send()
        .map_err(|_| Fault::Remote)?;
    response_status(saved.status().as_u16(), true)
}
fn disconnect() -> Result<()> {
    match fs::remove_file(path()?) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(Fault::Config),
    }
    println!(
        "Local access removed. You can also revoke access at https://www.spotify.com/account/apps/."
    );
    Ok(())
}
fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [action, client] if action == "connect" => connect(client),
        [action] if action == "disconnect" => disconnect(),
        [action] if action == "save" => save(),
        _ => {
            println!("barlets-spotify connect CLIENT_ID | disconnect | save < selection.json");
            Ok(())
        }
    }
}
fn main() {
    if let Err(f) = run() {
        // Avoid printing OAuth responses, credentials or user metadata.
        eprintln!(
            "{}",
            match f {
                Fault::Denied => "Spotify connection cancelled.",
                Fault::Config =>
                    "Check your Spotify application or run barlets-spotify connect CLIENT_ID.",
                Fault::Connect => "Spotify access unavailable. Please reconnect.",
                Fault::Slow => "Spotify rate limit. Wait before trying again.",
                Fault::Unmatched => "Spotify track and Windows playback did not match.",
                Fault::Remote => "Could not reach Spotify or complete the request.",
            }
        );
        std::process::exit(f as i32);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn no_active_track_and_empty_save_response_have_different_meanings() {
        assert_eq!(response_status(204, false), Err(Fault::Unmatched));
        assert_eq!(response_status(204, true), Ok(()));
        assert_eq!(response_status(200, true), Ok(()));
        assert_eq!(response_status(403, true), Err(Fault::Connect));
        assert_eq!(response_status(429, false), Err(Fault::Slow));
    }
    #[test]
    fn callback_needs_correct_state_path_and_single_code() {
        assert_eq!(
            callback(
                "GET /callback?code=Example%20code&state=state1 HTTP/1.1",
                "state1"
            )
            .unwrap(),
            "Example code"
        );
        for line in [
            "GET /callback?code=x&state=no HTTP/1.1",
            "GET /?code=x&state=state1 HTTP/1.1",
            "GET /callback?code=1&code=2&state=state1 HTTP/1.1",
            "GET /callback?error=denied&state=state1 HTTP/1.1",
            "POST /callback?code=x&state=state1 HTTP/1.1",
            "GET /callback?code=x HTTP/1.1",
        ] {
            assert!(callback(line, "state1").is_err());
        }
    }
    #[test]
    fn exact_song_only_skip_ads_episodes_local_or_remote_mismatches() {
        let track = json!({"currently_playing_type":"track","item":{"type":"track","is_local":false,
            "name":"Velvet Sky","artists":[{"name":"Sample Artist"}],"uri":"spotify:track:0123456789ABCDEFGHIJKL"}});
        assert_eq!(
            save_uri(&track, "Velvet Sky", "Sample Artist").unwrap(),
            "spotify:track:0123456789ABCDEFGHIJKL"
        );
        assert_eq!(
            save_uri(&track, "Another", "Sample Artist"),
            Err(Fault::Unmatched)
        );
        assert!(save_uri(&track, "Velvet Sky", "").is_err());
        assert!(save_uri(&track, "Velvet Sky", "Different").is_err());
        for (path, value) in [
            ("/item/is_local", json!(true)),
            ("/item/type", json!("episode")),
            ("/currently_playing_type", json!("ad")),
            ("/item/uri", json!("spotify:track:short")),
            (
                "/item/uri",
                json!("spotify:track:0123456789ABCDEFGHIJKL,spotify:track:123"),
            ),
        ] {
            let mut j = track.clone();
            *j.pointer_mut(path).unwrap() = value;
            assert!(save_uri(&j, "Velvet Sky", "Sample Artist").is_err());
        }
    }
    #[test]
    fn ambiguous_callback_inputs_are_refused() {
        for value in [
            "state=abc&state=abc&code=ok",
            "state=abc&code=",
            "state=abc&code=x&error=denied",
            "state=abc&code=x#foo",
        ] {
            assert!(callback(&format!("GET /callback?{value} HTTP/1.1"), "abc").is_err());
        }
    }
    #[test]
    fn host_and_id_are_explicit() {
        assert!(!valid_client_id(""));
        assert!(!valid_client_id("http://x.com/"));
        assert!(valid_client_id("0123456789abcdef0123456789abcdef"));
    }
    #[test]
    fn loopback_returns_immediately_on_a_confirmed_cancel_or_code() {
        use std::{net::TcpStream, sync::mpsc};
        for (parameters, expected) in [
            ("code=local-demo", Ok("local-demo".to_owned())),
            ("error=access_denied", Err(Fault::Denied)),
        ] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let addr = listener.local_addr().unwrap();
            let (tx, rx) = mpsc::channel();
            let thread =
                std::thread::spawn(move || tx.send(wait_for_code(listener, "expected")).unwrap());
            let mut socket = TcpStream::connect(addr).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(
                socket,
                "GET /callback?{parameters}&state=expected HTTP/1.1\r\nHost: {addr}\r\n\r\n"
            )
            .unwrap();
            assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), expected);
            let mut response = String::new();
            socket.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 200"));
            assert!(!response.contains("local-demo"));
            thread.join().unwrap();
        }
    }
    #[test]
    fn dpapi_round_trip_on_a_synthetic_record() {
        let input = b"fake-test-data";
        let sealed = protect(input, true).unwrap();
        assert_ne!(sealed, input);
        assert_eq!(protect(&sealed, false).unwrap(), input);
    }
}
