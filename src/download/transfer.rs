use super::{file::Pending, hls::Playlist, *};
use std::time::{Duration, Instant};

const DOCUMENT_LIMIT: usize = 2 * 1024 * 1024;
const MAX_ITEMS: usize = 100;
const BLOCK: usize = 64 * 1024;
const PREVIEW_LIMIT: usize = 1024 * 1024;
const REFRESH: Duration = Duration::from_millis(140);

enum Body {
    Http(net::Stream),
    #[cfg(test)]
    Fixture(&'static [u8]),
}
struct Response {
    url: String,
    mime: String,
    disposition: String,
    size: Option<u64>,
    body: Body,
}
type Fetch = fn(&str, &Control) -> Result<Response, Error>;
fn open(url: &str, control: &Control) -> Result<Response, Error> {
    let mut stream = net::open_with_proxy(url, &control.cancel, control.proxy.as_ref())?;
    Ok(Response {
        url: stream.url.clone(),
        mime: std::mem::take(&mut stream.mime),
        disposition: std::mem::take(&mut stream.disposition),
        size: stream.size,
        body: Body::Http(stream),
    })
}
impl Response {
    fn read(&mut self, buffer: &mut [u8], control: &Control) -> Result<usize, Error> {
        control.check()?;
        match &mut self.body {
            Body::Http(stream) => stream.read(buffer, &control.cancel),
            #[cfg(test)]
            Body::Fixture(bytes) => {
                std::io::Read::read(bytes, buffer).map_err(|_| Error::Incomplete)
            }
        }
    }
    fn small(mut self, limit: usize, control: &Control) -> Result<Vec<u8>, Error> {
        if self.size.is_some_and(|s| s > limit as u64) {
            return Err(Error::TooLarge);
        }
        let mut bytes = Vec::with_capacity(self.size.unwrap_or(4096) as usize);
        let mut buffer = [0; 8192];
        loop {
            let n = self.read(&mut buffer, control)?;
            if n == 0 {
                break;
            }
            if bytes.len() + n > limit {
                return Err(Error::TooLarge);
            }
            bytes.extend_from_slice(&buffer[..n]);
        }
        Ok(bytes)
    }
    fn text(self, control: &Control) -> Result<String, Error> {
        let data = self.small(DOCUMENT_LIMIT, control)?;
        String::from_utf8(data).map_err(|_| Error::Unsupported)
    }
    fn kind(&self) -> String {
        self.mime
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    }
    fn is_html(&self) -> bool {
        matches!(self.kind().as_str(), "text/html" | "application/xhtml+xml")
    }
    fn is_hls(&self) -> bool {
        matches!(
            self.kind().as_str(),
            "application/vnd.apple.mpegurl"
                | "audio/mpegurl"
                | "audio/x-mpegurl"
                | "application/mpegurl"
                | "application/x-mpegurl"
        ) || self
            .url
            .split(['?', '#'])
            .next()
            .is_some_and(|s| s.to_ascii_lowercase().ends_with(".m3u8"))
    }
}
/// Reject an error page returned with a successful HTTP status, including
/// when the MIME type was wrong. Validate HLS payloads before concatenation.
fn verify_start(data: &[u8], format: Option<(&str, usize)>) -> Result<(), Error> {
    let prefix = data
        .strip_prefix(&[0xef, 0xbb, 0xbf])
        .unwrap_or(data)
        .trim_ascii_start();
    if prefix.is_empty() && data.is_empty() {
        return Err(Error::Incomplete);
    }
    if [
        b"<!doctype html".as_slice(),
        b"<html",
        b"<script",
        b"<head",
        b"<svg",
        b"#EXTM3U",
        b"<MPD",
    ]
    .iter()
    .any(|start| {
        prefix
            .get(..start.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(start))
    }) || data.starts_with(b"MZ") && data.get(2..4) == Some(&[0x90, 0])
    {
        return Err(Error::Unsupported);
    }
    let valid = match format {
        None => true,
        Some(("track", _)) => data.get(4..8) == Some(&b"ftyp"[..]),
        Some(("ts", _)) => {
            data.len() >= 188 && data[0] == 0x47 && (data.len() <= 188 || data[188] == 0x47)
        }
        Some(("mp4", i)) => data.get(4..8).is_some_and(|tag| {
            if i == 0 {
                tag == b"ftyp"
            } else {
                matches!(
                    tag,
                    b"styp" | b"sidx" | b"moof" | b"emsg" | b"prft" | b"ftyp"
                )
            }
        }),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(Error::Unsupported)
    }
}

fn receive(
    control: &Control,
    buffer: &mut [u8],
    mut response: Response,
    out: &mut Pending,
    chunk: Option<(&str, usize, usize)>,
    mut received: impl FnMut(usize, Option<f64>) -> Result<(), Error>,
) -> Result<(), Error> {
    if response.is_html() || response.is_hls() {
        return Err(Error::Unsupported);
    }
    if response.size == Some(0) {
        return Err(Error::Incomplete);
    }
    let mut got = 0u64;
    loop {
        let mut used = response.read(buffer, control)?;
        if used == 0 {
            break;
        }
        if got == 0 {
            while used < 376 {
                let n = response.read(&mut buffer[used..376], control)?;
                if n == 0 {
                    break;
                }
                used += n;
            }
            verify_start(&buffer[..used], chunk.map(|(ext, id, _)| (ext, id)))?;
        }
        got = got.checked_add(used as u64).ok_or(Error::TooLarge)?;
        if response.size.is_some_and(|s| got > s) {
            return Err(Error::Incomplete);
        }
        out.write(&buffer[..used])?;
        let ratio = response.size.map(|s| got as f64 / s as f64);
        received(used, ratio)?;
    }
    if got == 0
        || response.size.is_some_and(|s| s != got)
        || matches!(chunk, Some(("ts", _, _))) && got % 188 != 0
    {
        return Err(Error::Incomplete);
    }
    Ok(())
}

struct Meter {
    current: Progress,
    sample: Instant,
    last: u64,
    file_start: u64,
    emitted: Instant,
}
impl Default for Meter {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            current: Progress::default(),
            sample: now,
            last: 0,
            file_start: 0,
            emitted: now,
        }
    }
}
impl Meter {
    fn add(&mut self, n: usize, within: Option<f64>) -> Result<bool, Error> {
        let p = &mut self.current;
        p.bytes = p.bytes.checked_add(n as u64).ok_or(Error::TooLarge)?;
        let items = p.count.max(1);
        p.fraction = within.or((items > 1).then_some(0.)).map(|ratio| {
            (((p.index.saturating_sub(1)) as f64 + ratio.clamp(0., 1.)) / items as f64).min(0.999)
                as f32
        });
        let now = Instant::now();
        let delta = now.duration_since(self.sample);
        if delta >= Duration::from_millis(380) {
            let next = ((p.bytes - self.last) as f64 / delta.as_secs_f64()) as u64;
            p.rate = if p.rate == 0 || delta.as_secs() > 4 {
                next
            } else {
                (p.rate.saturating_mul(2) + next) / 3
            };
            self.last = p.bytes;
            self.sample = now;
        }
        let refresh = now.duration_since(self.emitted) >= REFRESH;
        if refresh {
            self.emitted = now
        }
        Ok(refresh)
    }
}

struct Job<'a> {
    control: &'a Control,
    folder: &'a Path,
    send: &'a mut dyn FnMut(Event) -> bool,
    fetch: Fetch,
    buffer: Vec<u8>,
    meter: Meter,
    preview: bool,
    last: Option<PathBuf>,
}
impl Job<'_> {
    fn get(&self, link: &str) -> Result<Response, Error> {
        self.control.check()?;
        (self.fetch)(link, self.control)
    }
    fn post(&mut self, event: Event) -> Result<(), Error> {
        if (self.send)(event) {
            Ok(())
        } else {
            Err(Error::Cancelled)
        }
    }
    fn poster(&mut self, url: &str) {
        let Some(data) = self
            .get(url)
            .ok()
            .filter(|r| r.kind().starts_with("image/"))
            .and_then(|r| r.small(PREVIEW_LIMIT, self.control).ok())
        else {
            return;
        };
        if let Ok(Some(image)) = crate::media::remote_thumbnail(&data) {
            self.preview = (self.send)(Event::Artwork(Arc::new(image)));
        }
    }
    fn save(&mut self, out: Pending) -> Result<(), Error> {
        self.control.check()?;
        let path = out.finish()?;
        self.last = Some(path.clone());
        self.post(Event::Progress(self.meter.current))?;
        let bytes = self.meter.current.bytes - self.meter.file_start;
        self.post(Event::Saved(path.clone(), bytes))?;
        // A gallery can have no standalone poster. Show the first complete
        // image as soon as it is saved, without fetching another copy.
        if !self.preview
            && self.meter.current.count > 1
            && self.meter.current.index == 1
            && !self.control.cancel.load(Ordering::Acquire)
            && let Ok(Some(image)) = crate::media::file_thumbnail(&path)
        {
            self.post(Event::Artwork(Arc::new(image)))?;
            self.preview = true;
        }
        Ok(())
    }
    fn begin(&mut self, name: &str, size: Option<u64>) -> Result<Pending, Error> {
        let p = &mut self.meter.current;
        self.meter.file_start = p.bytes;
        p.total = if p.count == 1 { size } else { None };
        let event = Event::Item {
            name: name.into(),
            size,
            index: p.index,
            count: p.count,
        };
        self.post(event)?;
        self.control.check()?;
        Pending::create(self.folder, name)
    }
    fn pipe(
        &mut self,
        response: Response,
        out: &mut Pending,
        chunk: Option<(&str, usize, usize)>,
    ) -> Result<(), Error> {
        let meter = &mut self.meter;
        let send = &mut self.send;
        receive(
            self.control,
            &mut self.buffer,
            response,
            out,
            chunk,
            |used, ratio| {
                let part = if let Some((_, i, n)) = chunk {
                    Some((i as f64 + ratio.unwrap_or(0.)) / n as f64)
                } else {
                    ratio
                };
                if meter.add(used, part)? && !send(Event::Progress(meter.current)) {
                    return Err(Error::Cancelled);
                }
                Ok(())
            },
        )
    }
    fn hls(&mut self, mut response: Response, title: &str) -> Result<(), Error> {
        let origin = response.url.clone();
        let fallback = origin
            .split(['?', '#'])
            .next()
            .and_then(|s| s.rsplit('/').next())
            .and_then(|s| s.rsplit_once('.'))
            .map_or("", |t| t.0);
        let title = if title.is_empty() { fallback } else { title };
        // One master, with at most two nested variants. No key or live playlist fetches.
        for _ in 0..3 {
            let base = response.url.clone();
            let text = response.text(self.control)?;
            match hls::parse(&base, &text, self.control.quality)? {
                Playlist::Variant(next) => response = self.get(&next)?,
                Playlist::Segments { extension, urls } => {
                    let mime = if extension == "mp4" {
                        "video/mp4"
                    } else {
                        "video/mp2t"
                    };
                    let name = file::filename("", "", mime, title)?;
                    let mut out = self.begin(&name, None)?;
                    let count = urls.len();
                    for (i, url) in urls.into_iter().enumerate() {
                        let segment = self.get(&url)?;
                        self.pipe(segment, &mut out, Some((extension, i, count)))?;
                    }
                    return self.save(out);
                }
            }
        }
        Err(Error::Unsupported)
    }
    fn media(&mut self, response: Response, title: &str) -> Result<(), Error> {
        if response.is_html() {
            return Err(Error::Unsupported);
        }
        if response.is_hls() {
            return self.hls(response, title);
        }
        let name = file::filename(&response.url, &response.disposition, &response.mime, title)?;
        let mut out = self.begin(&name, response.size)?;
        self.pipe(response, &mut out, None)?;
        self.save(out)
    }

    fn platform(&mut self, base: &str, all: bool) -> Result<(), Error> {
        match platforms::select(base, self.control)? {
            platforms::Selection::Files(page) => self.collection(page, base, all),
            platforms::Selection::Pair(tracks) => self.join_tracks(tracks),
        }
    }

    // Each track is one ordinary request. The workers own their respective
    // file handles. Only byte counts cross the bounded channel. A failure
    // cancels the other stream, including when both have been paused.
    fn fetch_tracks(
        &mut self,
        tracks: &platforms::Tracks,
        video: &mut Pending,
        audio: &mut Pending,
    ) -> Result<(), Error> {
        use std::{sync::mpsc::sync_channel, thread};
        enum Report {
            Size(usize, u64),
            Bytes(usize),
            Failed(Error),
        }
        let control = self.control;
        let fetch = self.fetch;
        let mut sizes = tracks.sizes;
        let mut audio_buffer = vec![0; BLOCK];
        thread::scope(|scope| {
            let (tx, rx) = sync_channel(8);
            for (index, (link, file, buffer)) in [
                (tracks.video.as_str(), video, self.buffer.as_mut_slice()),
                (tracks.audio.as_str(), audio, audio_buffer.as_mut_slice()),
            ]
            .into_iter()
            .enumerate()
            {
                let report = tx.clone();
                let expected = sizes[index];
                let task = thread::Builder::new()
                    .name(
                        if index == 0 {
                            "video-track"
                        } else {
                            "audio-track"
                        }
                        .into(),
                    )
                    .spawn_scoped(scope, move || {
                        let result = (|| {
                            control.check()?;
                            let response = fetch(link, control)?;
                            if let Some(size) = response.size {
                                if expected.is_some_and(|s| s != size) {
                                    return Err(Error::Incomplete);
                                }
                                report
                                    .send(Report::Size(index, size))
                                    .map_err(|_| Error::Cancelled)?;
                            }
                            let mut written = 0u64;
                            receive(
                                control,
                                buffer,
                                response,
                                file,
                                Some(("track", index, 2)),
                                |used, _| {
                                    written += used as u64;
                                    if expected.is_some_and(|n| written > n) {
                                        return Err(Error::Incomplete);
                                    }
                                    report
                                        .send(Report::Bytes(used))
                                        .map_err(|_| Error::Cancelled)
                                },
                            )?;
                            if expected.is_some_and(|s| s != written) {
                                return Err(Error::Incomplete);
                            }
                            Ok(())
                        })();
                        if let Err(e) = result {
                            let _ = report.send(Report::Failed(e));
                        }
                    });
                if task.is_err() {
                    control.stop();
                    return Err(Error::Busy);
                }
            }
            drop(tx);
            let result = (|| {
                for report in rx {
                    let p = &mut self.meter.current;
                    match report {
                        Report::Failed(error) => return Err(error),
                        Report::Size(index, n) => {
                            sizes[index] = Some(n);
                            if let [Some(a), Some(b)] = sizes {
                                p.total = Some(a.checked_add(b).ok_or(Error::TooLarge)?);
                            }
                        }
                        Report::Bytes(n) => {
                            let progress = p
                                .total
                                .filter(|&s| s > 0)
                                .map(|total| (p.bytes as f64 + n as f64) / total as f64);
                            if self.meter.add(n, progress)?
                                && !(self.send)(Event::Progress(self.meter.current))
                            {
                                return Err(Error::Cancelled);
                            }
                        }
                    }
                }
                control.check()
            })();
            if result.is_err() {
                control.stop();
            }
            result
        })
    }
    fn join_tracks(&mut self, tracks: platforms::Tracks) -> Result<(), Error> {
        use std::io::{BufWriter, Write};
        if let Some(poster) = &tracks.poster {
            self.poster(poster)
        }
        let name = file::filename("", "", "video/mp4", &tracks.title)?;
        self.meter = Meter::default();
        self.meter.current.index = 1;
        self.meter.current.count = 1;
        let size = tracks.sizes[0]
            .zip(tracks.sizes[1])
            .and_then(|(v, a)| v.checked_add(a));
        let mut out = self.begin(&name, size)?;
        let mut video = Pending::track(self.folder)?;
        let mut audio = Pending::track(self.folder)?;
        self.fetch_tracks(&tracks, &mut video, &mut audio)?;
        self.meter.current.rate = 0;
        self.post(Event::Progress(self.meter.current))?;
        self.post(Event::Joining)?;
        self.control.check()?;
        {
            let mut writer = BufWriter::with_capacity(BLOCK, out.stream());
            mux::combine(video.stream(), audio.stream(), &mut writer, || {
                self.control.check()
            })?;
            writer.flush().map_err(|_| Error::Disk)?;
        }
        drop((video, audio));
        let length = out.stream().metadata().map_err(|_| Error::Disk)?.len();
        self.meter.current.bytes = length;
        self.meter.current.total = Some(length);
        self.save(out)
    }

    fn perform(&mut self, link: &str, all: bool) -> Result<(), Error> {
        let url = validate(link)?;
        if platforms::recognized(&url) && !pictures::recognizes(&url) {
            return self.platform(&url, all);
        }
        let endpoint = sites::endpoint(&url)
            .or_else(|| pictures::endpoint(&url))
            .or_else(|| social::endpoint(&url))
            .or_else(|| telegram::endpoint(&url));
        let response = self.get(endpoint.as_deref().unwrap_or(&url))?;
        self.meter.current.index = 1;
        self.meter.current.count = 1;
        if endpoint.is_none() && !response.is_html() {
            self.meter = Meter {
                current: self.meter.current,
                ..Default::default()
            };
            return self.media(response, "");
        }
        let base = if endpoint.is_some() {
            url
        } else {
            response.url.clone()
        };
        if endpoint.is_none() && platforms::recognized(&base) && !pictures::recognizes(&base) {
            drop(response);
            return self.platform(&base, all);
        }
        let document = response.text(self.control)?;
        if pictures::recognizes(&base) {
            let page = match pictures::extract(&base, &document) {
                Some(page) => page,
                None if platforms::recognized(&base) => return self.platform(&base, all),
                None => return Err(Error::Unsupported),
            };
            return self.collection(page, &base, all);
        }
        if audio::recognizes(&base) {
            let page = audio::extract(&base, &document).ok_or(Error::NoLink)?;
            return self.collection(page, &base, all);
        }
        let page = sites::extract_with_quality(&base, &document, self.control.quality)
            .or_else(|| social::extract(&base, &document))
            .or_else(|| telegram::extract(&base, &document))
            .or_else(|| {
                if endpoint.is_none() {
                    page::extract_with_quality(&base, &document, self.control.quality)
                } else {
                    None
                }
            })
            .filter(|page| !page.items.is_empty())
            .ok_or(Error::Unsupported)?;
        drop(document);
        self.collection(page, &base, all)
    }
    fn collection(&mut self, mut page: Page, base: &str, all: bool) -> Result<(), Error> {
        if page.items.is_empty() {
            return Err(Error::NoLink);
        }
        if !all {
            page.items.truncate(1)
        }
        if page.items.len() > MAX_ITEMS {
            return Err(Error::TooLarge);
        }
        if let Some(poster) = page.poster.take()
            && !page.items.contains(&poster)
            && poster != base
        {
            self.poster(&poster);
        }
        self.album(Album {
            page: Arc::new(page),
            saved: 0,
            bytes: 0,
        })
    }

    fn album(&mut self, plan: Album) -> Result<(), Error> {
        self.meter = Meter {
            current: plan.progress(),
            last: plan.bytes,
            ..Default::default()
        };
        if plan.page.items.len() > 1 && plan.saved == 0 {
            self.post(Event::Album(plan.clone()))?;
        }
        let page = plan.page;
        for (i, item) in page.items.iter().enumerate().skip(plan.saved) {
            self.meter.current.index = i + 1;
            let response = self.get(item)?;
            if matches!(
                response.kind().as_str(),
                "application/json"
                    | "application/xml"
                    | "text/xml"
                    | "text/plain"
                    | "application/dash+xml"
            ) && !response.is_hls()
            {
                return Err(Error::Unsupported);
            }
            let title = if self.meter.current.count > 1 && !page.title.trim().is_empty() {
                format!("{} {:02}", page.title, i + 1)
            } else {
                page.title.clone()
            };
            self.media(response, &title)?;
        }
        Ok(())
    }
}

/// Runs only on an explicit download worker. A thumbnail is optional. Report
/// successful publication first, so a slow Windows codec cannot block a new job.
pub fn run(
    input: &str,
    folder: Option<&Path>,
    all: bool,
    album: Option<Album>,
    control: &Control,
    mut send: impl FnMut(Event) -> bool,
) {
    let Some(destination) = folder.map(Path::to_owned).or_else(folder::default_folder) else {
        send(Event::Finished(Err(Error::Folder)));
        return;
    };
    let mut job = Job {
        control,
        folder: &destination,
        fetch: open,
        send: &mut send,
        buffer: vec![0; BLOCK],
        meter: Meter::default(),
        preview: false,
        last: None,
    };
    let result = match album {
        Some(plan) => job.album(plan),
        None => job.perform(input, all),
    };
    let needs_cover = result.is_ok() && !job.preview;
    let last = job.last.take();
    drop(job);
    if send(Event::Finished(result))
        && needs_cover
        && !control.cancel.load(Ordering::Acquire)
        && let Some(path) = last
        && let Ok(Some(image)) = crate::media::file_thumbnail(&path)
    {
        send(Event::Artwork(Arc::new(image)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        hash::{BuildHasher, RandomState},
    };
    fn fixture(link: &str, _: &Control) -> Result<Response, Error> {
        const SEGMENT: [u8; 188] = {
            let mut v = [0; 188];
            v[0] = 0x47;
            v
        };
        let (mime,bytes):(_, &'static [u8])=match link.strip_prefix("https://media.example.org/").ok_or(Error::Unsafe)?{
            "film"=>("text/html",br#"<html><head><title>Winter</title></head><body><video src="/film.mp4"></video></body></html>"#),
            "film.mp4"=>("video/mp4",b"sample-file"),
            "wrong.mp4"=>("video/mp4",b" <!DOCTYPE HTML><html>Access denied</html>"),
            "partial.mp4"=>("video/mp4",b"truncated"),
            "mix.m3u8"=>("application/vnd.apple.mpegurl",b"#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\n0.ts\n#EXTINF:5,\n1.ts\n#EXT-X-ENDLIST\n"),
            "quality.m3u8"=>("application/vnd.apple.mpegurl",b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9999,RESOLUTION=3840x2160\nhigh.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=1920x1080\nmix.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=10,RESOLUTION=426x240\nlow.m3u8\n"),
            "low.m3u8"=>("application/vnd.apple.mpegurl",b"#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\n0.ts\n#EXT-X-ENDLIST\n"),
            "high.m3u8"=>("application/vnd.apple.mpegurl",b"#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\n0.ts\n#EXTINF:5,\n1.ts\n#EXTINF:5,\n0.ts\n#EXT-X-ENDLIST\n"),
            "0.ts"|"1.ts"=>("video/mp2t",&SEGMENT),
            "photos"=>("text/html",br#"<html><head><meta property="og:type" content="article"><meta property="og:image" content="/a.jpg"><meta property="og:image" content="/b.jpg"></head></html>"#),
            "a.jpg"|"b.jpg"=>("image/jpeg",b"example-photo"),
            _=>return Err(Error::Missing)
        };
        Ok(Response {
            url: link.into(),
            mime: mime.into(),
            disposition: String::new(),
            size: Some(if link.contains("partial") {
                8052
            } else {
                bytes.len() as u64
            }),
            body: Body::Fixture(bytes),
        })
    }
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!(
                    "test-download-{:x}",
                    RandomState::new().hash_one("qa")
                ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn temporary_files(&self) -> usize {
            fs::read_dir(&self.0)
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|e| e == "part"))
                .count()
        }
        fn simulate(&self, suffix: &str, all: bool, cancel: bool) -> Result<Vec<PathBuf>, Error> {
            self.simulate_quality(suffix, all, cancel, super::super::Quality::default())
        }
        fn simulate_quality(
            &self,
            suffix: &str,
            all: bool,
            cancel: bool,
            quality: super::super::Quality,
        ) -> Result<Vec<PathBuf>, Error> {
            let c = Control::default().with_quality(quality);
            let mut paths = Vec::new();
            let mut receiver = |event: Event| {
                match event {
                    Event::Item { .. } if cancel => c.stop(),
                    Event::Saved(path, _) => paths.push(path),
                    _ => {}
                }
                true
            };
            let mut job = Job {
                folder: &self.0,
                control: &c,
                send: &mut receiver,
                fetch: fixture,
                buffer: vec![0; BLOCK],
                meter: Meter::default(),
                preview: false,
                last: None,
            };
            job.perform(&format!("https://media.example.org/{suffix}"), all)?;
            Ok(paths)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Ok(files) = fs::read_dir(&self.0) {
                for file in files.flatten() {
                    let _ = fs::remove_file(file.path());
                }
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn streams_named_media_and_concatenates_only_valid_finite_segments() {
        let folder = Scratch::new();
        let paths = folder.simulate("film", true, false).unwrap();
        assert_eq!(paths.len(), 1);
        assert_eq!(fs::read(&paths[0]).unwrap(), b"sample-file");
        let ts = folder.simulate("mix.m3u8", true, false).unwrap();
        assert_eq!(fs::metadata(&ts[0]).unwrap().len(), 376);
        assert_eq!(ts[0].extension().unwrap(), "ts");
        assert_eq!(folder.temporary_files(), 0);
    }
    #[test]
    fn job_quality_reaches_nested_hls_without_resizing_segments_or_direct_files() {
        use super::super::Quality;
        let folder = Scratch::new();
        for (quality, segments) in [
            (Quality::Hd, 1),
            (Quality::FullHd, 2),
            (Quality::Qhd, 2),
            (Quality::Uhd, 3),
            (Quality::Best, 3),
        ] {
            let paths = folder
                .simulate_quality("quality.m3u8", false, false, quality)
                .unwrap();
            assert_eq!(fs::metadata(&paths[0]).unwrap().len(), segments * 188);
            let direct = folder
                .simulate_quality("film.mp4", false, false, quality)
                .unwrap();
            assert_eq!(fs::read(&direct[0]).unwrap(), b"sample-file");
        }
        assert_eq!(folder.temporary_files(), 0);
    }
    #[test]
    fn gallery_selection_keeps_user_choice_and_names_unique() {
        let folder = Scratch::new();
        let first = folder.simulate("photos", false, false).unwrap();
        let all = folder.simulate("photos", true, false).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(all.len(), 2);
        assert_ne!(all[0], all[1]);
        assert!(!all.contains(&first[0]));
        assert_eq!(folder.temporary_files(), 0);
    }
    #[test]
    fn album_retry_keeps_confirmed_files_and_never_appends_partial_bytes_twice() {
        let scratch = Scratch::new();
        let mut state = State::default();
        for stop in [true, false] {
            let c = Control::default();
            let album = state.remaining();
            assert_eq!(album.is_some(), !stop);
            state.begin();
            let mut receiver = |event: Event| {
                if stop && matches!(event, Event::Saved(..)) {
                    c.stop();
                }
                state.accept(event, true);
                true
            };
            let mut job = Job {
                folder: &scratch.0,
                control: &c,
                send: &mut receiver,
                fetch: fixture,
                buffer: vec![0; BLOCK],
                meter: Meter::default(),
                preview: false,
                last: None,
            };
            let result = if let Some(album) = album {
                job.album(album)
            } else {
                job.perform("https://media.example.org/photos", true)
            };
            state.accept(Event::Finished(result), true);
            if stop {
                assert_eq!(state.stage, Stage::Failed(Error::Cancelled));
                assert_eq!(state.saved, 1);
                // Simulate bytes in the failed second file, which must not count.
                state.progress.bytes += 125;
            }
        }
        assert_eq!(state.stage, Stage::Done);
        assert!(state.remaining().is_none());
        assert_eq!(state.saved, 2);
        assert_eq!(state.progress.bytes, 2 * b"example-photo".len() as u64);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);
        assert_eq!(scratch.temporary_files(), 0);
    }
    #[test]
    #[ignore = "Offline media QA. Uses ffmpeg and ffprobe only as a fixture generator and independent verifier"]
    fn full_hd_two_stream_job_produces_a_playable_file_offline() {
        use std::{process::Command, sync::OnceLock};
        static AUDIO: OnceLock<Vec<u8>> = OnceLock::new();
        static VIDEO: OnceLock<Vec<u8>> = OnceLock::new();
        let scratch = Scratch::new();
        let v = scratch.0.join("video.mp4");
        let a = scratch.0.join("audio.m4a");
        // Use generated frames and silence. No service, personal media or audio devices.
        let result = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=navy:s=1920x1080:r=12:d=1",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo:d=1",
                "-map",
                "0:v",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-threads",
                "1",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&v)
            .args(["-map", "1:a", "-c:a", "aac", "-threads", "1"])
            .arg(&a)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        VIDEO.get_or_init(|| fs::read(&v).unwrap());
        AUDIO.get_or_init(|| fs::read(&a).unwrap());
        fs::remove_file(v).unwrap();
        fs::remove_file(a).unwrap();
        fn fetch(link: &str, _: &Control) -> Result<Response, Error> {
            let (source, mime) = match link {
                "video" => (&VIDEO, "video/mp4"),
                "audio" => (&AUDIO, "audio/mp4"),
                _ => return Err(Error::Missing),
            };
            let bytes = source.get().unwrap();
            Ok(Response {
                url: String::new(),
                mime: mime.into(),
                disposition: String::new(),
                size: Some(bytes.len() as u64),
                body: Body::Fixture(bytes),
            })
        }
        let mut output = None;
        let mut joined = false;
        {
            let control = Control::default();
            let mut receiver = |event| {
                match event {
                    Event::Joining => joined = true,
                    Event::Saved(path, _) => output = Some(path),
                    _ => {}
                }
                true
            };
            let mut job = Job {
                folder: &scratch.0,
                control: &control,
                send: &mut receiver,
                fetch,
                buffer: vec![0; BLOCK],
                meter: Meter::default(),
                preview: false,
                last: None,
            };
            job.join_tracks(platforms::Tracks {
                title: "Full HD".into(),
                poster: None,
                video: "video".into(),
                audio: "audio".into(),
                sizes: [None, None],
            })
            .unwrap();
        }
        assert!(joined);
        assert_eq!(scratch.temporary_files(), 0);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
        let path = output.unwrap();
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,codec_type,width,height,duration",
                "-of",
                "json",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(probe.status.success());
        let meta: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
        let streams = meta["streams"].as_array().unwrap();
        assert_eq!(streams.len(), 2);
        assert!(
            streams
                .iter()
                .any(|s| s["codec_name"] == "h264" && s["width"] == 1920 && s["height"] == 1080)
        );
        assert!(streams.iter().any(|s| s["codec_name"] == "aac"));
        let decode = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-xerror", "-threads", "1", "-i"])
            .arg(path)
            .args(["-map", "0", "-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            decode.status.success(),
            "{}",
            String::from_utf8_lossy(&decode.stderr)
        );
        eprintln!("{meta}");
    }

    #[test]
    fn concurrent_tracks_combine_progress_and_cancel_the_other_on_failure() {
        fn tracks() -> platforms::Tracks {
            platforms::Tracks {
                title: "Paired test".into(),
                poster: None,
                video: "video".into(),
                audio: "audio".into(),
                sizes: [None, None],
            }
        }
        fn track(link: &str, _: &Control) -> Result<Response, Error> {
            if link == "missing" {
                return Err(Error::Missing);
            }
            let bytes = if link == "video" {
                b"\0\0\0\x14ftypisomfakevideo".as_slice()
            } else {
                b"\0\0\0\x14ftypisomfakeaudio".as_slice()
            };
            Ok(Response {
                url: String::new(),
                mime: "video/mp4".into(),
                disposition: String::new(),
                size: Some(bytes.len() as u64),
                body: Body::Fixture(bytes),
            })
        }
        let scratch = Scratch::new();
        for case in 0..4 {
            {
                let control = Control::default();
                let mut plan = tracks();
                if case == 1 {
                    plan.audio = "missing".into();
                }
                if case == 2 {
                    plan.sizes[0] = Some(1);
                }
                if case == 3 {
                    control.stop();
                }
                let mut video = Pending::track(&scratch.0).unwrap();
                let mut audio = Pending::track(&scratch.0).unwrap();
                let mut job = Job {
                    control: &control,
                    folder: &scratch.0,
                    send: &mut |_| true,
                    fetch: track,
                    buffer: vec![0; BLOCK],
                    meter: Meter::default(),
                    preview: false,
                    last: None,
                };
                let result = job.fetch_tracks(&plan, &mut video, &mut audio);
                match case {
                    0 => {
                        assert_eq!(result, Ok(()));
                        let sum = video.stream().metadata().unwrap().len()
                            + audio.stream().metadata().unwrap().len();
                        assert!(sum > 30);
                        assert_eq!(job.meter.current.bytes, sum);
                        assert_eq!(job.meter.current.total, Some(sum));
                        assert!(!control.cancel.load(Ordering::Acquire));
                    }
                    1 => assert_eq!(result, Err(Error::Missing)),
                    2 => assert_eq!(result, Err(Error::Incomplete)),
                    _ => assert_eq!(result, Err(Error::Cancelled)),
                }
                assert_eq!(case != 0, control.cancel.load(Ordering::Acquire));
            }
            assert_eq!(scratch.temporary_files(), 0);
            assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
        }
    }

    #[test]
    fn error_html_short_reads_and_cancellation_never_publish_the_partial() {
        let folder = Scratch::new();
        for (path, cancel, error) in [
            ("wrong.mp4", false, Error::Unsupported),
            ("partial.mp4", false, Error::Incomplete),
            ("film.mp4", true, Error::Cancelled),
        ] {
            assert_eq!(folder.simulate(path, true, cancel), Err(error));
            assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
        }
    }
    #[test]
    #[ignore = "Internet access: save small open test assets inside an isolated disposable target directory"]
    fn check_public_downloads_to_an_isolated_folder() {
        let scratch = Scratch::new();
        let mut ok = 0;
        for (link, ext) in [
            ("https://commons.wikimedia.org/wiki/File:Example.jpg", "jpg"),
            (
                "https://developer.mozilla.org/shared-assets/videos/flower.mp4",
                "mp4",
            ),
            (
                "https://developer.mozilla.org/shared-assets/audio/t-rex-roar.mp3",
                "mp3",
            ),
        ] {
            let mut s = State::default();
            s.begin();
            run(
                link,
                Some(&scratch.0),
                false,
                None,
                &Control::default(),
                |event| {
                    s.accept(event, false);
                    true
                },
            );
            assert_eq!(scratch.temporary_files(), 0);
            eprintln!(
                "{ext} stage={:?} received={} preview={} saved={}",
                s.stage,
                s.progress.bytes,
                s.cover.is_some(),
                s.saved
            );
            if s.stage != Stage::Done {
                continue;
            }
            let path = s.file.unwrap();
            let bytes = fs::read(path.as_path()).unwrap();
            assert!(path.starts_with(&scratch.0));
            assert_eq!(path.extension().unwrap().to_ascii_lowercase(), ext);
            assert_eq!(bytes.len() as u64, s.progress.bytes);
            assert_eq!(s.saved, 1);
            assert!(bytes.len() > 800);
            match ext {
                "mp4" => assert_eq!(&bytes[4..8], b"ftyp"),
                "jpg" => assert!(bytes.starts_with(b"\xff\xd8\xff")),
                "mp3" => assert!(bytes.starts_with(b"ID3") || bytes[0] == 0xff),
                _ => unreachable!(),
            }
            ok += 1;
        }
        assert_eq!(ok, 3);
    }
    #[test]
    #[ignore = "Network, yt-dlp and ffprobe: one CC BY 3.0 Big Buck Bunny (Blender Foundation) transfer into a temporary QA directory"]
    fn check_full_public_pair() {
        let scratch = Scratch::new();
        let mut state = State::default();
        let mut joined = false;
        let mut stamp = std::time::Instant::now();
        state.begin();
        run(
            "https://www.youtube.com/watch?v=YE7VzlLtp-4",
            Some(&scratch.0),
            true,
            None,
            &Control::default(),
            |event| {
                match &event {
                    Event::Joining => {
                        joined = true;
                        eprintln!("joining two tracks");
                    }
                    Event::Item { size, .. } => eprintln!("size: {size:?}"),
                    Event::Progress(p) if stamp.elapsed().as_secs() >= 15 => {
                        eprintln!("received {} bytes", p.bytes);
                        stamp = std::time::Instant::now();
                    }
                    _ => {}
                }
                state.accept(event, false);
                true
            },
        );
        assert_eq!(scratch.temporary_files(), 0);
        eprintln!(
            "stage={:?} received={} preview={} saved={} joined={joined}",
            state.stage,
            state.progress.bytes,
            state.cover.is_some(),
            state.saved
        );
        assert_eq!(state.stage, Stage::Done);
        assert_eq!(state.saved, 1);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
        let path = state.file.unwrap();
        assert_eq!(state.file_size, fs::metadata(&path).unwrap().len());
        assert_eq!(path.extension().unwrap(), "mp4");
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,codec_type,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .unwrap();
        let text = String::from_utf8(probe.stdout).unwrap();
        eprintln!("{text}");
        assert!(probe.status.success());
        assert!(text.contains("video") && text.contains("audio"));
        assert_eq!(text.lines().count(), 2);
    }
    #[test]
    #[ignore = "Internet access: single photo from the official Telegram public example channel"]
    fn check_public_widget_photo() {
        let scratch = Scratch::new();
        let mut s = State::default();
        s.begin();
        run(
            "https://t.me/telegram/457",
            Some(&scratch.0),
            false,
            None,
            &Control::default(),
            |event| {
                s.accept(event, false);
                true
            },
        );
        eprintln!(
            "stage={:?} received={} preview={} saved={}",
            s.stage,
            s.progress.bytes,
            s.cover.is_some(),
            s.saved
        );
        assert_eq!(s.stage, Stage::Done);
        let path = s.file.unwrap();
        assert!(path.starts_with(&scratch.0));
        assert_eq!(path.extension().unwrap(), "jpg");
        let bytes = fs::read(path).unwrap();
        assert!(bytes.starts_with(b"\xff\xd8\xff"));
    }
    #[test]
    fn meter_handles_unknown_length_large_transfers_and_collection_weights() {
        let mut m = Meter::default();
        m.current.index = 1;
        m.current.count = 1;
        m.add(6 * 1024 * 1024 * 1024, None).unwrap();
        assert_eq!(m.current.fraction, None);
        assert_eq!(m.current.bytes, 6 * 1024 * 1024 * 1024);
        m.current.index = 2;
        m.current.count = 3;
        m.add(1, Some(0.5)).unwrap();
        assert_eq!(m.current.fraction, Some(0.5));
        m.current.index = 3;
        m.add(1, Some(1.)).unwrap();
        assert!(m.current.fraction.unwrap() < 1.);
    }
}
