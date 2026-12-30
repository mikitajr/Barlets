//! Remux one complete, self-contained AVC track and one AAC track. Accept
//! progressive files or a fully indexed series of simple DASH fragments.
//! Decode and composition times stay on each media clock. Only the movie
//! clock changes. Check all tables before writing to the unpublished file.
use super::Error::{self, Disk, Incomplete, TooLarge, Unsupported};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;

type Result<T> = std::result::Result<T, Error>;
type Tag = [u8; 4];
const MAX_MOVIE: usize = 8 * 1024 * 1024;
const BLOCK: usize = 64 * 1024;
const FTYP: &[u8] = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41";

fn require(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(Unsupported) }
}

fn read(source: &mut impl Read, buf: &mut [u8]) -> Result<()> {
    source.read_exact(buf).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            Incomplete
        } else {
            Disk
        }
    })
}

// Fixed fields are read only after checking the containing record's length.
fn word(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}
fn number(bytes: &[u8], wide: bool) -> u64 {
    if wide {
        u64::from_be_bytes(bytes[..8].try_into().unwrap())
    } else {
        u64::from(word(bytes))
    }
}
fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (a, b) = data.split_at_checked(n).ok_or(Incomplete)?;
    *data = b;
    Ok(a)
}

struct Input {
    movie: Vec<u8>,
    data: Range<u64>,
    fragments: Option<Fragments>,
}

fn scan(
    source: &mut (impl Read + Seek),
    video: bool,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<Input> {
    let length = source.seek(SeekFrom::End(0)).map_err(|_| Disk)?;
    let (mut brand, mut movie, mut data) = (false, None, None);
    let mut at = 0;
    for _ in 0..64 {
        check()?;
        if at == length {
            require(brand)?;
            return Ok(Input {
                movie: movie.ok_or(Unsupported)?,
                data: data.ok_or(Unsupported)?,
                fragments: None,
            });
        }
        source.seek(SeekFrom::Start(at)).map_err(|_| Disk)?;
        let mut head = [0; 8];
        read(source, &mut head)?;
        let (size, header) = match word(&head) {
            0 if &head[4..] == b"mdat" => (length - at, 8),
            1 => {
                let mut extended = [0; 8];
                read(source, &mut extended)?;
                (u64::from_be_bytes(extended), 16)
            }
            n => (u64::from(n), 8),
        };
        if size < header || size > length - at {
            return Err(Incomplete);
        }
        let payload = size - header;
        match &head[4..] {
            b"ftyp" if !brand => {
                require((8..=4096).contains(&payload) && payload % 4 == 0)?;
                brand = true;
            }
            b"moov" if movie.is_none() => {
                if payload > MAX_MOVIE as u64 {
                    return Err(TooLarge);
                }
                let mut bytes = vec![0; payload as usize];
                for block in bytes.chunks_mut(BLOCK) {
                    check()?;
                    read(source, block)?;
                }
                movie = Some(bytes);
            }
            b"mdat" if data.is_none() && payload > 0 => data = Some(at + header..at + size),
            b"sidx" if brand && data.is_none() => {
                let movie = movie.ok_or(Unsupported)?;
                if payload > BLOCK as u64 {
                    return Err(TooLarge);
                }
                let mut index = vec![0; payload as usize];
                read(source, &mut index)?;
                let fragments = indexed(source, video, &index, at + size, length, check)?;
                return Ok(Input {
                    movie,
                    data: 0..fragments.size,
                    fragments: Some(fragments),
                });
            }
            b"free" | b"skip" | b"wide" => {}
            _ => return Err(Unsupported),
        }
        at += size;
    }
    Err(TooLarge)
}

#[derive(Clone, Copy)]
struct Atom<'a> {
    tag: Tag,
    bytes: &'a [u8],
}
struct Boxes<'a>(Vec<Atom<'a>>);

impl<'a> Boxes<'a> {
    // Every container has a finite allowlist. Reject duplicates,
    // protected entries, auxiliary encryption data and track references.
    fn parse(mut data: &'a [u8], allowed: &[&Tag]) -> Result<Self> {
        let mut boxes = Self(Vec::new());
        while !data.is_empty() {
            let head = take(&mut data, 8)?;
            let tag = head[4..].try_into().unwrap();
            require(allowed.contains(&&tag) && boxes.get(&tag).is_none())?;
            let payload = match word(head) {
                1 => number(take(&mut data, 8)?, true).checked_sub(16),
                n => u64::from(n).checked_sub(8),
            }
            .ok_or(Incomplete)?;
            let n = usize::try_from(payload).map_err(|_| TooLarge)?;
            boxes.0.push(Atom {
                tag,
                bytes: take(&mut data, n)?,
            });
        }
        Ok(boxes)
    }
    fn get(&self, name: &Tag) -> Option<&'a [u8]> {
        self.0.iter().find(|a| a.tag == *name).map(|a| a.bytes)
    }
    fn need(&self, name: &Tag) -> Result<&'a [u8]> {
        self.get(name).ok_or(Unsupported)
    }
    fn child(&self, name: &Tag, allowed: &[&Tag]) -> Result<Self> {
        Self::parse(self.need(name)?, allowed)
    }
}

fn version(bytes: &[u8]) -> Result<bool> {
    match bytes.first() {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => Err(Unsupported),
    }
}

// MPEG-4 Systems descriptors have a 1..4 byte base-128 length, including
// padded encodings. Each nested descriptor is bounded by its parent.
fn descriptor<'a>(data: &mut &'a [u8], tag: u8) -> Result<&'a [u8]> {
    require(take(data, 1)?[0] == tag)?;
    let mut size = 0;
    for _ in 0..4 {
        let byte = take(data, 1)?[0];
        size = (size << 7) | usize::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return take(data, size);
        }
    }
    Err(Unsupported)
}

fn aac(mut esds: &[u8]) -> Result<&[u8]> {
    require(word(take(&mut esds, 4)?) == 0)?;
    let mut es = descriptor(&mut esds, 3)?;
    // No URL, upstream or dependent stream. mp4a alone also covers non-AAC codecs.
    let head = take(&mut es, 3)?;
    require(esds.is_empty() && head[2] & 0xe0 == 0)?;
    let mut config = descriptor(&mut es, 4)?;
    require(take(&mut config, 13)?[..2] == [0x40, 0x15])?;
    let asc = descriptor(&mut config, 5)?;
    require(config.is_empty() && asc.len() >= 2 && matches!(asc[0] >> 3, 1..=5 | 17 | 29))?;
    if !es.is_empty() {
        require(descriptor(&mut es, 6)? == [2] && es.is_empty())?;
    }
    Ok(&head[..2])
}

fn avc(mut config: &[u8]) -> Result<()> {
    let head = take(&mut config, 6)?;
    require(head[0] == 1 && head[4] & 3 != 2)?;
    // Require decoder configuration with both SPS and PPS records.
    for ty in [7, 8] {
        let n = if ty == 7 {
            head[5] & 31
        } else {
            take(&mut config, 1)?[0]
        };
        require(n > 0)?;
        for _ in 0..n {
            let size = u16::from_be_bytes(take(&mut config, 2)?.try_into().unwrap());
            require(size != 0 && take(&mut config, usize::from(size))?[0] & 31 == ty)?;
        }
    }
    Ok(())
}

fn descriptions(dinf: &[u8], mut stsd: &[u8], video: bool) -> Result<Option<usize>> {
    let base = stsd.as_ptr() as usize;
    let mut refs = Boxes::parse(dinf, &[b"dref"])?.need(b"dref")?;
    let single = [0, 0, 0, 0, 0, 0, 0, 1];
    require(take(&mut refs, 8)? == single)?;
    require(Boxes::parse(refs, &[b"url "])?.need(b"url ")? == [0, 0, 0, 1])?;
    require(take(&mut stsd, 8)? == single)?;
    let codec = if video { b"avc1" } else { b"mp4a" };
    let mut bytes = Boxes::parse(stsd, &[codec])?.need(codec)?;
    let entry = take(&mut bytes, if video { 78 } else { 28 })?;
    require(entry[6..8] == [0, 1])?;
    if video {
        require(entry[24..26] != [0, 0] && entry[26..28] != [0, 0])?;
        let info = Boxes::parse(
            bytes,
            &[b"avcC", b"btrt", b"pasp", b"colr", b"clap", b"fiel"],
        )?;
        avc(info.need(b"avcC")?)?;
        Ok(None)
    } else {
        require(entry[8..10] == [0, 0] && entry[16..18] != [0, 0])?;
        let info = Boxes::parse(bytes, &[b"esds", b"btrt", b"chan"])?;
        let id = aac(info.need(b"esds")?)?;
        // id is the two-byte ES_ID subslice of this sample description.
        Ok(Some(id.as_ptr() as usize - base))
    }
}

// The three clock headers differ in their fixed tail and in the reserved
// field between a track ID and its movie-clock duration.
struct Header<'a> {
    flags: u32,
    created: u64,
    modified: u64,
    value: u32,
    duration: u64,
    tail: &'a [u8],
}
impl<'a> Header<'a> {
    fn parse(mut bytes: &'a [u8], tag: &Tag) -> Result<Self> {
        let wide = version(bytes)?;
        let n = if wide { 8 } else { 4 };
        let flags = word(take(&mut bytes, 4)?) & 0x00ff_ffff;
        let created = number(take(&mut bytes, n)?, wide);
        let modified = number(take(&mut bytes, n)?, wide);
        let value = word(take(&mut bytes, 4)?);
        if tag == b"tkhd" {
            take(&mut bytes, 4)?;
        }
        let duration = number(take(&mut bytes, n)?, wide);
        let len = match tag {
            b"tkhd" => 60,
            b"mvhd" => 80,
            _ => 4,
        };
        require(
            bytes.len() == len
                && value > 0
                && duration > 0
                && duration < if wide { u64::MAX } else { u64::from(u32::MAX) },
        )?;
        if tag == b"mvhd" {
            require(word(bytes) == 1 << 16)?;
        }
        Ok(Self {
            flags,
            created,
            modified,
            value,
            duration,
            tail: bytes,
        })
    }
    fn emit(&self, out: &mut Vec<u8>, tag: &Tag, value: u32, duration: u64) {
        let start = begin(out, tag);
        let wide = self.created.max(self.modified).max(duration) >= u64::from(u32::MAX);
        let flags = if tag == b"tkhd" { self.flags | 3 } else { 0 };
        put(out, flags | (u32::from(wide) << 24));
        integer(out, self.created, wide);
        integer(out, self.modified, wide);
        put(out, value);
        if tag == b"tkhd" {
            put(out, 0);
        }
        integer(out, duration, wide);
        let tail = out.len();
        out.extend(self.tail);
        if tag == b"mvhd" {
            out[tail + 76..].copy_from_slice(&3u32.to_be_bytes());
        } else {
            // Both tracks play together, never as mutually exclusive alternatives.
            out[tail + 10..tail + 12].fill(0);
        }
        finish(out, start);
    }
}

struct Edit {
    duration: u64,
    time: i64,
}

fn edits(edts: Option<&[u8]>, duration: u64, media_end: u64) -> Result<Vec<Edit>> {
    let Some(container) = edts else {
        return Ok(Vec::new());
    };
    let mut list = Boxes::parse(container, &[b"elst"])?.need(b"elst")?;
    let wide = version(list)?;
    let n = if wide { 8 } else { 4 };
    let head = take(&mut list, 8)?;
    let count = word(&head[4..]);
    require((1..=64).contains(&count))?;
    let mut total = 0u64;
    let mut entries = Vec::new();
    for _ in 0..count {
        let span = number(take(&mut list, n)?, wide);
        let raw = number(take(&mut list, n)?, wide);
        let time = if wide {
            raw as i64
        } else {
            i64::from(raw as i32)
        };
        require(span > 0 && (time == -1 || (time >= 0 && (time as u64) < media_end)))?;
        require(word(take(&mut list, 4)?) == 1 << 16)?;
        total = total.checked_add(span).ok_or(TooLarge)?;
        entries.push(Edit {
            duration: span,
            time,
        });
    }
    require(list.is_empty() && total == duration && entries.iter().any(|e| e.time >= 0))?;
    Ok(entries)
}

fn records(mut bytes: &[u8], width: usize, signed: bool) -> Result<&[u8]> {
    let head = take(&mut bytes, 8)?;
    require(word(head) == 0 || (signed && word(head) == (1 << 24)))?;
    if bytes.len() % width != 0 || bytes.len() / width != word(&head[4..]) as usize {
        return Err(Incomplete);
    }
    require(!bytes.is_empty())?;
    Ok(bytes)
}

// Only the unprotected audio roll-recovery grouping is supported. Preserve it
// for correct preroll when seeking into AAC streams.
fn groups(table: &Boxes<'_>, count: u32) -> Result<()> {
    let Some(mut descriptions) = table.get(b"sgpd") else {
        return require(table.get(b"sbgp").is_none());
    };
    let head = take(&mut descriptions, 16)?;
    let group = &head[4..8];
    let entries = word(&head[12..]);
    require(
        matches!(group, b"roll" | b"prol")
            && word(head) == 1 << 24
            && word(&head[8..]) == 2
            && descriptions.len() as u64 == u64::from(entries) * 2,
    )?;
    let mut runs = table.need(b"sbgp")?;
    let head = take(&mut runs, 12)?;
    require(
        word(head) == 0
            && group == &head[4..8]
            && runs.len() as u64 == u64::from(word(&head[8..])) * 8,
    )?;
    let mut total = 0u64;
    for run in runs.chunks_exact(8) {
        require(word(&run[4..]) <= entries)?;
        total += u64::from(word(run));
    }
    require(total == u64::from(count))
}

fn timing(table: &Boxes<'_>, count: u32, duration: u64) -> Result<u64> {
    let mut total = 0u64;
    let mut ticks = 0u64;
    for pair in records(table.need(b"stts")?, 8, false)?.chunks_exact(8) {
        let n = u64::from(word(pair));
        let delta = u64::from(word(&pair[4..]));
        require(n > 0 && delta > 0)?;
        total += n;
        ticks = ticks.checked_add(n * delta).ok_or(TooLarge)?;
    }
    require(total == u64::from(count) && ticks == duration)?;
    // With B frames the edit list can begin after a positive composition offset.
    let mut extra = 0;
    if let Some(ctts) = table.get(b"ctts") {
        total = 0;
        for pair in records(ctts, 8, true)?.chunks_exact(8) {
            let n = word(pair);
            require(n > 0)?;
            total += u64::from(n);
            let delay = word(&pair[4..]);
            if ctts[0] == 0 || (delay as i32) >= 0 {
                extra = extra.max(delay);
            }
        }
        require(total == u64::from(count))?;
    }
    if let Some(stss) = table.get(b"stss") {
        let mut last = 0;
        for entry in records(stss, 4, false)?.chunks_exact(4) {
            let sync = word(entry);
            require(sync > last && sync <= count)?;
            last = sync;
        }
    }
    if let Some(mut sdtp) = table.get(b"sdtp") {
        require(word(take(&mut sdtp, 4)?) == 0 && sdtp.len() == count as usize)?;
    }
    groups(table, count)?;
    duration.checked_add(u64::from(extra)).ok_or(TooLarge)
}

struct Chunks<'a> {
    offsets: &'a [u8],
    wide: bool,
    bytes: Range<u64>,
}

fn chunks<'a>(
    table: &Boxes<'a>,
    data: &Range<u64>,
    duration: u64,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<(Chunks<'a>, u64)> {
    let mut sizes = table.need(b"stsz")?;
    let head = take(&mut sizes, 12)?;
    let fixed = word(&head[4..]);
    let count = word(&head[8..]);
    require(word(head) == 0 && count != 0)?;
    let expected = if fixed == 0 { u64::from(count) * 4 } else { 0 };
    if sizes.len() as u64 != expected {
        return Err(Incomplete);
    }
    let media_end = timing(table, count, duration)?;
    let (offsets, wide) = match (table.get(b"stco"), table.get(b"co64")) {
        (Some(t), None) => (t, false),
        (None, Some(t)) => (t, true),
        _ => return Err(Unsupported),
    };
    let width = if wide { 8 } else { 4 };
    let offsets = records(offsets, width, false)?;
    let mut mapping = records(table.need(b"stsc")?, 12, false)?
        .chunks_exact(12)
        .peekable();
    let mut per_chunk = 0;
    let mut remaining = count;
    let start = number(offsets, wide);
    let mut end = start;
    require(start >= data.start && start < data.end)?;
    for (i, bytes) in offsets.chunks_exact(width).enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        let chunk = i as u32 + 1;
        if let Some(run) = mapping.next_if(|row| word(row) == chunk) {
            per_chunk = word(&run[4..]);
            require(word(&run[8..]) == 1)?;
        }
        // A single, ordered contiguous span per input allows bounded sequential
        // copies without any unreferenced bytes or per-chunk allocation.
        require(number(bytes, wide) == end && per_chunk != 0 && per_chunk <= remaining)?;
        remaining -= per_chunk;
        let mut length = u64::from(fixed) * u64::from(per_chunk);
        if fixed == 0 {
            let records = take(&mut sizes, per_chunk as usize * 4)?;
            for (j, sample) in records.chunks_exact(4).enumerate() {
                if j != 0 && j % 16384 == 0 {
                    check()?;
                }
                let size = word(sample);
                require(size > 0)?;
                length += u64::from(size);
            }
        }
        end = end.checked_add(length).ok_or(TooLarge)?;
        if end > data.end {
            return Err(Incomplete);
        }
    }
    require(remaining == 0 && mapping.next().is_none())?;
    Ok((
        Chunks {
            offsets,
            wide,
            bytes: start..end,
        },
        media_end,
    ))
}

// A complete indexed DASH file has an empty initial sample table. Only
// support direct, adjacent moof/mdat pairs with a single self-contained
// run per fragment. Drop the framing and give each payload one chunk in
// the same contiguous address space used by the progressive table walk.
struct Fragments {
    id: u32,
    scale: u32,
    duration: u64,
    size: u64,
    spans: Vec<(u64, Range<u64>)>,
    tables: Vec<u8>,
}

#[derive(Default)]
struct Columns {
    times: Vec<u8>,
    sizes: Vec<u8>,
    sync: Vec<u8>,
    composition: Vec<u8>,
    mapping: Vec<u8>,
    offsets: Vec<u8>,
}

fn run(list: &mut Vec<u8>, count: u32, value: u32) {
    if let Some(last) = list.last_chunk_mut::<8>()
        && word(&last[4..]) == value
    {
        let n = word(last) + count;
        last[..4].copy_from_slice(&n.to_be_bytes());
    } else {
        put(list, count);
        put(list, value);
    }
}

impl Columns {
    fn emit(&self, out: &mut Vec<u8>, wide: bool) {
        for (tag, width, bytes) in [
            (b"stts", 8, &self.times),
            (b"stss", 4, &self.sync),
            (b"ctts", 8, &self.composition),
            (b"stsc", 12, &self.mapping),
            (b"stsz", 4, &self.sizes),
            (
                if wide { b"co64" } else { b"stco" },
                if wide { 8 } else { 4 },
                &self.offsets,
            ),
        ] {
            if bytes.is_empty() {
                continue;
            }
            let start = begin(out, tag);
            put(out, 0);
            if tag == b"stsz" {
                put(out, 0);
            }
            put(out, (bytes.len() / width) as u32);
            out.extend(bytes);
            finish(out, start);
        }
    }

    fn fragment(
        &mut self,
        video: bool,
        meta: &Fragments,
        moof: &[u8],
        payload: u32,
        ticks: u32,
        check: &mut impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let number_in_file = meta.spans.len() as u32 + 1;
        let movie = Boxes::parse(moof, &[b"mfhd", b"traf"])?;
        let mfhd = movie.need(b"mfhd")?;
        require(mfhd.len() == 8 && word(mfhd) == 0 && word(&mfhd[4..]) == number_in_file)?;
        let traf = movie.child(b"traf", &[b"tfhd", b"tfdt", b"trun"])?;
        let tfhd = traf.need(b"tfhd")?;
        // default-base-is-moof, description index 1 and fixed duration.
        // Audio also declares default sample flags (all sync).
        require(if video {
            tfhd.len() == 16 && word(tfhd) == 0x02000a
        } else {
            tfhd.len() == 20 && word(tfhd) == 0x02002a && word(&tfhd[16..]) == 0
        })?;
        require(word(&tfhd[4..]) == meta.id && word(&tfhd[8..]) == 1)?;
        let delta = word(&tfhd[12..]);
        let time = traf.need(b"tfdt")?;
        let wide = version(time)?;
        require(
            time.len() == if wide { 12 } else { 8 }
                && word(time) & 0x00ff_ffff == 0
                && number(&time[4..], wide) == meta.duration,
        )?;

        // Require sizes and an explicit moof-relative pointer to this mdat.
        // Video additionally carries flags and unsigned composition offsets.
        let mut rows = traf.need(b"trun")?;
        let head = take(&mut rows, 12)?;
        let count = word(&head[4..]);
        let width = if video { 12 } else { 4 };
        require(
            word(head) == if video { 0xe01 } else { 0x201 }
                && word(&head[8..]) as usize == moof.len() + 16
                && count > 0
                && delta != 0
                && count.checked_mul(delta) == Some(ticks)
                && rows.len() as u64 == u64::from(count) * width as u64,
        )?;
        // Worst case per sample: 4-byte size, 4-byte sync index, 8-byte
        // composition run. Leave room for the per-fragment tables too.
        if self.sizes.len() / 4 + count as usize > 500_000 {
            return Err(TooLarge);
        }
        let mut sum = 0u64;
        for (i, row) in rows.chunks_exact(width).enumerate() {
            if i != 0 && i % 4096 == 0 {
                check()?;
            }
            let size = word(row);
            require(size != 0)?;
            sum += u64::from(size);
            put(&mut self.sizes, size);
            if video {
                match word(&row[4..]) {
                    0 => put(&mut self.sync, (self.sizes.len() / 4) as u32),
                    0x10000 if i != 0 => {}
                    _ => return Err(Unsupported),
                }
                run(&mut self.composition, 1, word(&row[8..]));
            }
        }
        require(sum == u64::from(payload))?;
        run(&mut self.times, count, delta);
        put(&mut self.mapping, number_in_file);
        put(&mut self.mapping, count);
        put(&mut self.mapping, 1);
        Ok(())
    }
}

fn indexed(
    source: &mut (impl Read + Seek),
    video: bool,
    index: &[u8],
    mut at: u64,
    length: u64,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<Fragments> {
    // All fragments must be present in one file, starting at time zero
    // immediately after a single v0 index. Never resolve external references.
    let mut entries = index;
    let head = take(&mut entries, 24)?;
    let count = word(&head[20..]);
    require(word(head) == 0 && head[12..20] == [0; 8] && (1..=4096).contains(&count))?;
    if entries.len() != count as usize * 12 {
        return Err(Incomplete);
    }
    let mut meta = Fragments {
        id: word(&head[4..]),
        scale: word(&head[8..]),
        duration: 0,
        size: 0,
        spans: Vec::new(),
        tables: Vec::new(),
    };
    let wide = length > u64::from(u32::MAX);
    let mut tables = Columns::default();
    let mut moof = Vec::new();
    for entry in entries.chunks_exact(12) {
        check()?;
        let size = word(entry);
        let ticks = word(&entry[4..]);
        require((16..=i32::MAX as u32).contains(&size) && word(&entry[8..]) == 0x90000000)?;
        if u64::from(size) > length - at {
            return Err(Incomplete);
        }
        let next = at + u64::from(size);
        source.seek(SeekFrom::Start(at)).map_err(|_| Disk)?;
        let mut head = [0; 8];
        read(source, &mut head)?;
        let n = word(&head);
        require(&head[4..] == b"moof" && (8..=size - 8).contains(&n))?;
        if n > 1024 * 1024 {
            return Err(TooLarge);
        }
        moof.resize(n as usize - 8, 0);
        for block in moof.chunks_mut(BLOCK) {
            check()?;
            read(source, block)?;
        }
        read(source, &mut head)?;
        require(&head[4..] == b"mdat" && word(&head) == size - n)?;
        let payload = size - n - 8;
        tables.fragment(video, &meta, &moof, payload, ticks, check)?;
        integer(&mut tables.offsets, meta.size, wide);
        meta.spans
            .push((meta.duration, next - u64::from(payload)..next));
        meta.size += u64::from(payload);
        meta.duration += u64::from(ticks);
        at = next;
    }
    require(at == length)?;
    tables.emit(&mut meta.tables, wide);
    Ok(meta)
}

struct Track<'a> {
    movie: Header<'a>,
    track: Header<'a>,
    edits: Vec<Edit>,
    media: [&'a [u8]; 2],
    media_header: Atom<'a>,
    dinf: &'a [u8],
    table: Boxes<'a>,
    es_id: Option<usize>,
    chunks: Chunks<'a>,
    fragments: Option<&'a Fragments>,
}

impl<'a> Track<'a> {
    fn parse(
        input: &'a Input,
        video: bool,
        check: &mut impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        check()?;
        // Drop file-level metadata and object descriptors from the source movies.
        let root = Boxes::parse(
            &input.movie,
            &[b"mvhd", b"trak", b"udta", b"meta", b"iods", b"mvex"],
        )?;
        let movie = Header::parse(root.need(b"mvhd")?, b"mvhd")?;
        let trak = root.child(b"trak", &[b"tkhd", b"edts", b"mdia", b"udta"])?;
        let track = Header::parse(trak.need(b"tkhd")?, b"tkhd")?;
        let mdia = trak.child(b"mdia", &[b"mdhd", b"hdlr", b"minf", b"elng"])?;
        let mdhd = mdia.need(b"mdhd")?;
        let clock = Header::parse(mdhd, b"mdhd")?;
        let hdlr = mdia.need(b"hdlr")?;
        let handler = if video { b"vide" } else { b"soun" };
        require(hdlr.len() >= 24 && &hdlr[8..12] == handler)?;
        let tag = if video { b"vmhd" } else { b"smhd" };
        let minf = mdia.child(b"minf", &[tag, b"dinf", b"stbl"])?;
        let media_header = Atom {
            tag: *tag,
            bytes: minf.need(tag)?,
        };
        require(media_header.bytes.len() == if video { 12 } else { 8 })?;
        let dinf = minf.need(b"dinf")?;
        let allowed = &[
            b"stsd", b"stts", b"ctts", b"stss", b"stsc", b"stsz", b"stco", b"co64", b"sgpd",
            b"sbgp", b"sdtp",
        ];
        let mut table = minf.child(b"stbl", allowed)?;
        let es_id = descriptions(dinf, table.need(b"stsd")?, video)?;
        if let Some(f) = &input.fragments {
            require(f.id == track.value && f.scale == clock.value && f.duration == clock.duration)?;
            let defaults = root.child(b"mvex", &[b"trex"])?.need(b"trex")?;
            require(
                defaults.len() == 24
                    && word(defaults) == 0
                    && word(&defaults[4..]) == f.id
                    && word(&defaults[8..]) == 1
                    && defaults[12..] == [0; 12],
            )?;
            // No mixed progressive/fragmented tables or extra sample groups.
            for key in [b"stts", b"stsc", b"stco"] {
                require(table.need(key)? == [0; 8])?;
            }
            require(table.need(b"stsz")? == [0; 12])?;
            let sync = table.get(b"stss");
            require(
                sync.is_none_or(|bytes| bytes == [0; 8])
                    && table.0.len() == 5 + usize::from(sync.is_some()),
            )?;
            let bytes = table.need(b"stsd")?;
            table = Boxes::parse(&f.tables, allowed)?;
            table.0.insert(
                0,
                Atom {
                    tag: *b"stsd",
                    bytes,
                },
            );
        } else {
            require(root.get(b"mvex").is_none())?;
        }
        let (chunks, media_end) = chunks(&table, &input.data, clock.duration, check)?;
        let edits = edits(trak.get(b"edts"), track.duration, media_end)?;
        // A one-track movie has the duration of that track. Allow one tick
        // of rounding when converting between movie and media time.
        require(movie.duration.abs_diff(track.duration) <= 1)?;
        let media_ticks = |duration: u64| u128::from(duration) * u128::from(movie.value);
        let movie_ticks = |duration: u64| u128::from(duration) * u128::from(clock.value);
        let tolerance = u128::from(movie.value.max(clock.value));
        if edits.is_empty() {
            require(
                movie_ticks(track.duration).abs_diff(media_ticks(clock.duration)) <= tolerance,
            )?;
        }
        for edit in &edits {
            if edit.time >= 0 {
                let available = media_end - edit.time as u64;
                require(movie_ticks(edit.duration) <= media_ticks(available) + tolerance)?;
            }
        }
        Ok(Self {
            movie,
            track,
            edits,
            media: [mdhd, hdlr],
            media_header,
            dinf,
            table,
            es_id,
            chunks,
            fragments: input.fragments.as_ref(),
        })
    }

    fn duration(&self, scale: u32) -> Result<u64> {
        self.track
            .duration
            .checked_mul(u64::from(scale / self.movie.value))
            .filter(|&n| n <= i64::MAX as u64)
            .ok_or(TooLarge)
    }

    fn emit(&self, out: &mut Vec<u8>, id: u32, scale: u32, large: bool) -> Result<Range<usize>> {
        let duration = self.duration(scale)?;
        let trak = begin(out, b"trak");
        self.track.emit(out, b"tkhd", id, duration);
        if !self.edits.is_empty() {
            let edts = begin(out, b"edts");
            let list = begin(out, b"elst");
            let wide = duration >= u64::from(u32::MAX)
                || self.edits.iter().any(|e| e.time > i64::from(i32::MAX));
            put(out, u32::from(wide) << 24);
            put(out, self.edits.len() as u32);
            for edit in &self.edits {
                // Segment durations use movie time. Media time (including -1
                // for a leading empty edit) and AAC priming are never rescaled.
                integer(
                    out,
                    edit.duration * u64::from(scale / self.movie.value),
                    wide,
                );
                integer(out, edit.time as u64, wide);
                put(out, 1 << 16);
            }
            finish(out, list);
            finish(out, edts);
        }
        let mdia = begin(out, b"mdia");
        leaf(out, b"mdhd", self.media[0]);
        leaf(out, b"hdlr", self.media[1]);
        let minf = begin(out, b"minf");
        leaf(out, &self.media_header.tag, self.media_header.bytes);
        leaf(out, b"dinf", self.dinf);
        let stbl = begin(out, b"stbl");
        for atom in &self.table.0 {
            if matches!(&atom.tag, b"stco" | b"co64") {
                continue;
            }
            let base = out.len() + 8;
            leaf(out, &atom.tag, atom.bytes);
            if &atom.tag == b"stsd"
                && let Some(i) = self.es_id
            {
                out[base + i..base + i + 2].copy_from_slice(&(id as u16).to_be_bytes());
            }
        }
        let offsets = begin(out, if large { b"co64" } else { b"stco" });
        put(out, 0);
        let width = if self.chunks.wide { 8 } else { 4 };
        let count = self.chunks.offsets.len() / width;
        put(out, count as u32);
        let pos = out.len();
        out.resize(pos + count * if large { 8 } else { 4 }, 0);
        let range = pos..out.len();
        for start in [offsets, stbl, minf, mdia, trak] {
            finish(out, start);
        }
        Ok(range)
    }
}

fn put(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_be_bytes());
}
fn integer(out: &mut Vec<u8>, n: u64, wide: bool) {
    if wide {
        out.extend(n.to_be_bytes());
    } else {
        put(out, n as u32);
    }
}
fn begin(out: &mut Vec<u8>, tag: &Tag) -> usize {
    let pos = out.len();
    put(out, 0);
    out.extend(tag);
    pos
}
fn finish(out: &mut [u8], start: usize) {
    // At most two capped movie boxes, even when widening all chunk offsets.
    let len = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&len.to_be_bytes());
}
fn leaf(out: &mut Vec<u8>, tag: &Tag, bytes: &[u8]) {
    let start = begin(out, tag);
    out.extend(bytes);
    finish(out, start);
}

fn common_scale(a: u32, b: u32) -> Result<u32> {
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    (a / x)
        .checked_mul(b)
        .filter(|n| *n <= i32::MAX as u32)
        .ok_or(Unsupported)
}

struct Part {
    time: u128,
    source: usize,
    bytes: Range<u64>,
}

fn layout(video: &Track<'_>, audio: &Track<'_>) -> Vec<Part> {
    // Keep corresponding DASH chunks near each other in the output file.
    // Compare decode times exactly, without changing either media clock.
    // Ordinary progressive tracks already have a single contiguous span.
    let mut parts = Vec::new();
    for (source, track, other) in [(0, video, audio), (1, audio, video)] {
        if let Some(f) = track.fragments {
            let scale = other.fragments.map_or(1, |f| f.scale);
            for (start, bytes) in &f.spans {
                parts.push(Part {
                    time: u128::from(*start) * u128::from(scale),
                    source,
                    bytes: bytes.clone(),
                });
            }
        } else {
            parts.push(Part {
                time: 0,
                source,
                bytes: track.chunks.bytes.clone(),
            });
        }
    }
    parts.sort_unstable_by_key(|p| (p.time, p.source));
    parts
}

fn offset(dst: &mut [u8], value: u64) -> Result<()> {
    if dst.len() == 8 {
        dst.copy_from_slice(&value.to_be_bytes());
    } else {
        dst.copy_from_slice(&u32::try_from(value).map_err(|_| TooLarge)?.to_be_bytes());
    }
    Ok(())
}

fn header(
    video: &Track<'_>,
    audio: &Track<'_>,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<(Vec<u8>, Vec<Part>)> {
    let size = |track: &Track<'_>| track.chunks.bytes.end - track.chunks.bytes.start;
    let payload = size(video).checked_add(size(audio)).ok_or(TooLarge)?;
    if payload > i64::MAX as u64 - 5 * MAX_MOVIE as u64 {
        return Err(TooLarge);
    }
    // The movie is small relative to 4 GiB. Promote tables near the limit
    // before calculating absolute file offsets, so their own sizes stay fixed.
    let wide = video.chunks.wide
        || audio.chunks.wide
        || payload + 5 * MAX_MOVIE as u64 > u64::from(u32::MAX);
    let scale = common_scale(video.movie.value, audio.movie.value)?;
    let duration = video.duration(scale)?.max(audio.duration(scale)?);
    let mut out = FTYP.to_vec();
    let movie = begin(&mut out, b"moov");
    video.movie.emit(&mut out, b"mvhd", scale, duration);
    let v = video.emit(&mut out, 1, scale, wide)?;
    let a = audio.emit(&mut out, 2, scale, wide)?;
    finish(&mut out, movie);
    if let Ok(n) = u32::try_from(payload + 8) {
        put(&mut out, n);
        out.extend(b"mdat");
    } else {
        put(&mut out, 1);
        out.extend(b"mdat");
        out.extend((payload + 16).to_be_bytes());
    }
    let parts = layout(video, audio);
    let mut tables = [v, a];
    let mut base = out.len() as u64;
    let width = if wide { 8 } else { 4 };
    for part in &parts {
        let track = [video, audio][part.source];
        let table = &mut tables[part.source];
        // A DASH payload has exactly one chunk. For a progressive span
        // translate every original absolute offset by the span's movement.
        if track.fragments.is_some() {
            require(table.len() >= width)?;
            let end = table.start + width;
            offset(&mut out[table.start..end], base)?;
            table.start = end;
        } else {
            let source = &track.chunks;
            let old = source.offsets.chunks_exact(if source.wide { 8 } else { 4 });
            let new = out[table.clone()].chunks_exact_mut(width);
            for (i, (dst, src)) in new.zip(old).enumerate() {
                if i % 4096 == 0 {
                    check()?;
                }
                offset(dst, base + (number(src, source.wide) - source.bytes.start))?;
            }
            table.start = table.end;
        }
        base += part.bytes.end - part.bytes.start;
    }
    require(tables.iter().all(Range::is_empty) && base - out.len() as u64 == payload)?;
    Ok((out, parts))
}

fn assemble<S: Read + Seek>(
    video: &mut S,
    audio: &mut S,
    out: &mut impl Write,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<()> {
    check()?;
    let ranges = {
        let vi = scan(video, true, check)?;
        let ai = scan(audio, false, check)?;
        let v = Track::parse(&vi, true, check)?;
        let a = Track::parse(&ai, false, check)?;
        let (front, ranges) = header(&v, &a, check)?;
        for block in front.chunks(BLOCK) {
            check()?;
            out.write_all(block).map_err(|_| Disk)?;
        }
        ranges
    };
    let mut buf = vec![0; BLOCK];
    let mut inputs = [video, audio];
    for part in ranges {
        let src = &mut inputs[part.source];
        let range = part.bytes;
        src.seek(SeekFrom::Start(range.start)).map_err(|_| Disk)?;
        let mut left = range.end - range.start;
        while left > 0 {
            check()?;
            let n = left.min(BLOCK as u64) as usize;
            read(src, &mut buf[..n])?;
            out.write_all(&buf[..n]).map_err(|_| Disk)?;
            left -= n as u64;
        }
    }
    check()
}

/// Inputs are read from their beginnings. The writer must start at byte zero.
/// The caller publishes the completed file only on success.
pub(super) fn combine(
    video: &mut File,
    audio: &mut File,
    output: &mut impl Write,
    mut check: impl FnMut() -> Result<()>,
) -> Result<()> {
    assemble(video, audio, output, &mut check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Cursor};

    fn words(out: &mut Vec<u8>, values: &[u32]) {
        for &value in values {
            put(out, value);
        }
    }

    // Structural fixtures only. Two chunks and three samples exercise the
    // table walk without storing any external audio or video in the project.
    fn input(video: bool, wide: bool, sample: u32) -> Vec<u8> {
        let mut f = FTYP.to_vec();
        let data = begin(&mut f, b"mdat");
        let first = f.len();
        f.resize(first + 3 * sample as usize, if video { 0x56 } else { 0x41 });
        finish(&mut f, data);
        let moov = begin(&mut f, b"moov");
        let mut mvhd = [0; 100];
        let (scale, duration): (u32, u32) = if video { (1000, 3000) } else { (90, 315) };
        mvhd[12..16].copy_from_slice(&scale.to_be_bytes());
        mvhd[16..20].copy_from_slice(&duration.to_be_bytes());
        mvhd[20..24].copy_from_slice(&65536u32.to_be_bytes());
        leaf(&mut f, b"mvhd", &mvhd);
        let trak = begin(&mut f, b"trak");
        let mut tkhd = [0; 84];
        tkhd[15] = 1;
        tkhd[20..24].copy_from_slice(&duration.to_be_bytes());
        leaf(&mut f, b"tkhd", &tkhd);
        if !video {
            let edts = begin(&mut f, b"edts");
            let list = begin(&mut f, b"elst");
            words(&mut f, &[0, 2, 45, u32::MAX, 65536, 270, 0, 65536]);
            finish(&mut f, list);
            finish(&mut f, edts);
        }
        let mdia = begin(&mut f, b"mdia");
        let mut mdhd = [0; 24];
        mdhd[12..16].copy_from_slice(&48000u32.to_be_bytes());
        mdhd[16..20].copy_from_slice(&144000u32.to_be_bytes());
        leaf(&mut f, b"mdhd", &mdhd);
        let mut hdlr = [0; 24];
        hdlr[8..12].copy_from_slice(if video { b"vide" } else { b"soun" });
        leaf(&mut f, b"hdlr", &hdlr);
        let minf = begin(&mut f, b"minf");
        if video {
            leaf(&mut f, b"vmhd", &[0; 12]);
        } else {
            leaf(&mut f, b"smhd", &[0; 8]);
        }
        let dinf = begin(&mut f, b"dinf");
        let refs = begin(&mut f, b"dref");
        words(&mut f, &[0, 1]);
        leaf(&mut f, b"url ", &[0, 0, 0, 1]);
        finish(&mut f, refs);
        finish(&mut f, dinf);
        let stbl = begin(&mut f, b"stbl");
        let desc = begin(&mut f, b"stsd");
        words(&mut f, &[0, 1]);
        if video {
            let avc = begin(&mut f, b"avc1");
            let mut fields = [0; 78];
            fields[7] = 1;
            fields[25] = 64;
            fields[27] = 48;
            f.extend(fields);
            leaf(
                &mut f,
                b"avcC",
                &[1, 66, 0, 10, 255, 225, 0, 1, 0x67, 1, 0, 1, 0x68],
            );
            finish(&mut f, avc);
        } else {
            let aac = begin(&mut f, b"mp4a");
            let mut fields = [0; 28];
            fields[7] = 1;
            fields[17] = 2;
            f.extend(fields);
            leaf(
                &mut f,
                b"esds",
                &[
                    0, 0, 0, 0, 3, 25, 0, 1, 0, 4, 17, 0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    5, 2, 0x11, 0x90, 6, 1, 2,
                ],
            );
            finish(&mut f, aac);
        }
        finish(&mut f, desc);
        let timing = begin(&mut f, b"stts");
        words(&mut f, &[0, 1, 3, 48000]);
        finish(&mut f, timing);
        let sizes = begin(&mut f, b"stsz");
        if video {
            words(&mut f, &[0, 0, 3, sample - 1, sample + 1, sample]);
        } else {
            words(&mut f, &[0, sample, 3]);
        }
        finish(&mut f, sizes);
        let map = begin(&mut f, b"stsc");
        words(&mut f, &[0, 2, 1, 2, 1, 2, 1, 1]);
        finish(&mut f, map);
        let offsets = begin(&mut f, if wide { b"co64" } else { b"stco" });
        words(&mut f, &[0, 2]);
        integer(&mut f, first as u64, wide);
        integer(&mut f, first as u64 + u64::from(sample) * 2, wide);
        for at in [offsets, stbl, minf, mdia, trak, moov] {
            finish(&mut f, at);
        }
        f
    }
    fn field(data: &[u8], tag: &Tag, index: usize) -> usize {
        data.windows(4)
            .enumerate()
            .filter(|(_, s)| *s == tag)
            .nth(index)
            .unwrap()
            .0
            + 4
    }

    fn mux(v: &[u8], a: &[u8], out: &mut Vec<u8>) -> Result<()> {
        assemble(
            &mut Cursor::new(v),
            &mut Cursor::new(a),
            out,
            &mut || Ok(()),
        )
    }

    fn indexed(video: bool) -> Vec<u8> {
        let mut f = input(video, false, 4);
        f.drain(FTYP.len()..field(&f, b"moov", 0) - 8);
        f.truncate(field(&f, b"stts", 0) - 8);
        for tag in [b"stts", b"stsc", b"stco"] {
            leaf(&mut f, tag, &[0; 8]);
        }
        leaf(&mut f, b"stsz", &[0; 12]);
        for tag in [b"stbl", b"minf", b"mdia", b"trak"] {
            let pos = field(&f, tag, 0) - 8;
            finish(&mut f, pos);
        }
        let ext = begin(&mut f, b"mvex");
        let defaults = begin(&mut f, b"trex");
        words(&mut f, &[0, 1, 1, 0, 0, 0]);
        for pos in [defaults, ext, FTYP.len()] {
            finish(&mut f, pos);
        }
        let index = begin(&mut f, b"sidx");
        words(&mut f, &[0, 1, 48000, 0, 0, 2]);
        let entries = f.len();
        for n in [2, 1] {
            words(&mut f, &[0, n * 48000, 0x90000000]);
        }
        finish(&mut f, index);
        for (i, n) in [2, 1].into_iter().enumerate() {
            let moof = begin(&mut f, b"moof");
            let movie = begin(&mut f, b"mfhd");
            words(&mut f, &[0, i as u32 + 1]);
            finish(&mut f, movie);
            let track = begin(&mut f, b"traf");
            let flags = begin(&mut f, b"tfhd");
            if video {
                words(&mut f, &[0x2000a, 1, 1, 48000]);
            } else {
                words(&mut f, &[0x2002a, 1, 1, 48000, 0]);
            }
            finish(&mut f, flags);
            let time = begin(&mut f, b"tfdt");
            words(&mut f, &[0, 96000 * i as u32]);
            finish(&mut f, time);
            let run = begin(&mut f, b"trun");
            words(&mut f, &[if video { 0xe01 } else { 0x201 }, n, 0]);
            for j in 0..n {
                put(&mut f, 4);
                if video {
                    words(&mut f, &[j << 16, 512 * (1 - j)]);
                }
            }
            for pos in [run, track, moof] {
                finish(&mut f, pos);
            }
            let offset = (f.len() + 8 - moof) as u32;
            f[run + 16..run + 20].copy_from_slice(&offset.to_be_bytes());
            leaf(
                &mut f,
                b"mdat",
                &[if video { 0x56 } else { 0x41 }; 8][..4 * n as usize],
            );
            let span = (f.len() - moof) as u32;
            let pos = entries + i * 12;
            f[pos..pos + 4].copy_from_slice(&span.to_be_bytes());
        }
        f
    }

    #[test]
    fn indexed_fragments_become_regular_chunks_with_composition_and_sync_samples() {
        let mut out = Vec::new();
        mux(&indexed(true), &indexed(false), &mut out).unwrap();
        let start = field(&out, b"mdat", 0);
        assert_eq!(out[start..start + 8], [0x56; 8]);
        assert_eq!(out[start + 8..start + 16], [0x41; 8]);
        assert_eq!(out[start + 16..start + 20], [0x56; 4]);
        assert_eq!(out[start + 20..], [0x41; 4]);
        for i in [0, 1] {
            let offsets = &out[field(&out, b"stco", i) + 8..];
            assert_eq!(word(offsets), start as u32 + 8 * i as u32);
            assert_eq!(word(&offsets[4..]), start as u32 + 16 + 4 * i as u32);
        }
        let sync = &out[field(&out, b"stss", 0) + 4..];
        assert_eq!((word(sync), word(&sync[4..]), word(&sync[8..])), (2, 1, 3));
        let pts = &out[field(&out, b"ctts", 0) + 8..];
        assert_eq!(
            (word(&pts[4..]), word(&pts[12..]), word(&pts[20..])),
            (512, 0, 512)
        );
        assert!(
            !out.windows(4)
                .any(|s| matches!(s, b"mvex" | b"moof" | b"sidx"))
        );
    }

    #[test]
    fn incomplete_discontinuous_or_protected_fragments_are_rejected_before_output() {
        let video = indexed(true);
        let audio = indexed(false);
        let mut out = Vec::new();
        for (tag, index, offset, value) in [
            (b"sidx", 0, 24, 0x80000010u32), // indirect reference
            (b"sidx", 0, 28, 1),             // index duration
            (b"trex", 0, 4, 2),              // wrong track
            (b"tfhd", 0, 0, 0x2000b),        // external base
            (b"tfdt", 1, 4, 0),              // timeline overlap
            (b"mfhd", 1, 4, 3),              // missing fragment
            (b"trun", 0, 8, 8),              // offset into moof
            (b"trun", 0, 12, 9),             // size beyond mdat
            (b"trun", 0, 4, u32::MAX),
        ] {
            let mut broken = video.clone();
            let pos = field(&broken, tag, index) + offset;
            broken[pos..pos + 4].copy_from_slice(&value.to_be_bytes());
            assert!(
                mux(&broken, &audio, &mut out).is_err(),
                "{tag:?} + {offset}"
            );
            assert!(out.is_empty());
        }
        for tag in [b"saio", b"senc", b"saiz", b"uuid"] {
            let mut broken = video.clone();
            let pos = field(&broken, b"trun", 1);
            broken[pos - 4..pos].copy_from_slice(tag);
            assert_eq!(mux(&broken, &audio, &mut out), Err(Unsupported));
            assert!(out.is_empty());
        }
        let mut oversized = video.clone();
        let moof = field(&oversized, b"moof", 0) - 8;
        let entry = field(&oversized, b"sidx", 0) + 24;
        let n = 1024 * 1024 + 1u32;
        oversized[moof..moof + 4].copy_from_slice(&n.to_be_bytes());
        oversized[entry..entry + 4].copy_from_slice(&(n + 8).to_be_bytes());
        oversized.resize(moof + n as usize + 8, 0);
        assert_eq!(mux(&oversized, &audio, &mut out), Err(TooLarge));
        assert!(out.is_empty());
        for n in 0..video.len() {
            assert!(mux(&video[..n], &audio, &mut out).is_err());
            assert!(out.is_empty());
        }
    }

    #[test]
    fn two_tracks_keep_chunks_and_media_times_with_distinct_movie_scales() {
        for wide in [false, true] {
            let mut out = Vec::new();
            mux(&input(true, false, 4), &input(false, wide, 6), &mut out).unwrap();
            let start = field(&out, b"mdat", 0);
            assert_eq!(out[start..start + 12], [0x56; 12]);
            assert_eq!(out[start + 12..], [0x41; 18]);
            let mv = &out[field(&out, b"mvhd", 0)..];
            assert_eq!(
                (word(&mv[12..]), word(&mv[16..]), word(&mv[96..])),
                (9000, 31500, 3)
            );
            for i in [0, 1] {
                let tk = &out[field(&out, b"tkhd", i)..];
                assert_eq!(word(&tk[12..]), i as u32 + 1);
                assert_eq!(word(&tk[20..]), [27000, 31500][i]);
                let md = &out[field(&out, b"mdhd", i)..];
                assert_eq!(word(&md[12..]), 48000);
                let table = if wide { b"co64" } else { b"stco" };
                let pos = &out[field(&out, table, i) + 8..];
                let width = if wide { 8 } else { 4 };
                let base = start as u64 + [0, 12][i];
                assert_eq!(number(pos, wide), base);
                assert_eq!(number(&pos[width..], wide), base + [8, 12][i]);
            }
            let edit = &out[field(&out, b"elst", 0) + 8..];
            assert_eq!(
                (word(edit), word(&edit[4..]), word(&edit[12..])),
                (4500, u32::MAX, 27000)
            );
            let es_id = field(&out, b"esds", 0) + 6;
            assert_eq!(&out[es_id..es_id + 2], &[0, 2]);
        }
    }

    #[test]
    fn widening_offsets_and_movie_times_does_not_change_the_media_clock() {
        let vi = scan(
            &mut Cursor::new(input(true, false, 4)),
            true,
            &mut || Ok(()),
        )
        .unwrap();
        let ai = scan(&mut Cursor::new(input(false, false, 6)), false, &mut || {
            Ok(())
        })
        .unwrap();
        let mut v = Track::parse(&vi, true, &mut || Ok(())).unwrap();
        let mut a = Track::parse(&ai, false, &mut || Ok(())).unwrap();
        // Simulate large validated spans in the header writer without
        // allocating, seeking or reading a multi-gigabyte fixture.
        let big = u64::from(u32::MAX) + 32;
        v.chunks.bytes.end = v.chunks.bytes.start + big;
        a.track.duration = big;
        a.edits[1].duration = big - a.edits[0].duration;
        let (front, _) = header(&v, &a, &mut || Ok(())).unwrap();
        let offsets = field(&front, b"co64", 1) + 8;
        assert_eq!(number(&front[offsets..], true), big + front.len() as u64);
        assert_eq!(number(&front[front.len() - 8..], true), big + 18 + 16);
        let mvhd = field(&front, b"mvhd", 0);
        let tkhd = field(&front, b"tkhd", 1);
        assert_eq!(
            Header::parse(&front[mvhd..mvhd + 112], b"mvhd")
                .unwrap()
                .duration,
            big * 100
        );
        assert_eq!(
            Header::parse(&front[tkhd..tkhd + 96], b"tkhd")
                .unwrap()
                .duration,
            big * 100
        );
        let list = field(&front, b"elst", 0);
        assert_eq!(front[list], 1);
        assert_eq!(number(&front[list + 16..], true), u64::MAX);
        assert_eq!(word(&front[field(&front, b"mdhd", 1) + 12..]), 48000);
        assert_eq!(common_scale(90000, 48000), Ok(720000));
        assert_eq!(common_scale(90001, 89999), Err(Unsupported));
    }

    #[test]
    fn invalid_audio_object_types_dependencies_and_edit_times_are_refused() {
        let video = input(true, false, 4);
        let audio = input(false, true, 6);
        for (tag, offset, byte) in [
            (b"esds", 8, 0x40),  // URL flag
            (b"esds", 11, 0x6b), // MP3 object type inside mp4a
            (b"esds", 26, 0x40), // unsupported audio object type
            (b"elst", 15, 0xfe), // negative media time other than -1
            (b"elst", 24, 1),    // edit starts beyond the media
            (b"elst", 31, 1),    // fractional play rate
        ] {
            let mut bad = audio.clone();
            let index = field(&bad, tag, 0) + offset;
            bad[index] = byte;
            let mut out = Vec::new();
            assert!(mux(&video, &bad, &mut out).is_err(), "{tag:?} + {offset}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn bad_boxes_protection_and_external_references_are_rejected_before_writing() {
        let audio = input(false, false, 5);
        let video = input(true, false, 4);
        for (old, new) in [
            (b"mdat", b"moof"),
            (b"stts", b"senc"),
            (b"stsc", b"saio"),
            (b"stsd", b"pssh"),
            (b"avcC", b"sinf"),
            (b"avc1", b"encv"),
            (b"minf", b"mvex"),
        ] {
            let mut bytes = video.clone();
            let end = field(&bytes, old, usize::from(old == b"avc1"));
            bytes[end - 4..end].copy_from_slice(new);
            let mut out = Vec::new();
            assert_eq!(mux(&bytes, &audio, &mut out), Err(Unsupported));
            assert!(out.is_empty());
        }
        for (tag, offset, n) in [
            (b"url ", 0, 0),
            (b"stts", 8, 5),
            (b"stsz", 4, 4),
            (b"stsc", 16, 2),
            (b"stco", 8, 0),
            (b"stco", 12, 41),
            (b"stco", 4, u32::MAX),
            (b"stsz", 20, 2000),
            (b"mdhd", 12, 0),
        ] {
            let mut bytes = video.clone();
            let pos = field(&bytes, tag, 0) + offset;
            bytes[pos..pos + 4].copy_from_slice(&n.to_be_bytes());
            let mut out = Vec::new();
            assert!(mux(&bytes, &audio, &mut out).is_err());
            assert!(out.is_empty());
        }
        let mut other = audio;
        let pos = field(&other, b"mp4a", 0);
        other[pos - 4..pos].copy_from_slice(b"enca");
        assert_eq!(mux(&video, &other, &mut Vec::new()), Err(Unsupported));
    }

    #[test]
    fn truncated_and_oversized_atoms_never_produce_a_partial_header() {
        let video = input(true, false, 4);
        let audio = input(false, true, 4);
        let mut out = Vec::new();
        for n in 0..video.len() {
            assert!(mux(&video[..n], &audio, &mut out).is_err());
            assert!(out.is_empty());
        }
        let mut broken = video;
        let pos = field(&broken, b"stbl", 0);
        broken[pos - 8..pos - 4].copy_from_slice(&1u32.to_be_bytes());
        broken[pos..pos + 8].fill(0xff);
        assert!(mux(&broken, &audio, &mut out).is_err());
        assert!(out.is_empty());
        let mut oversized = vec![0; MAX_MOVIE + 9];
        let n = oversized.len() as u32;
        oversized[..4].copy_from_slice(&n.to_be_bytes());
        oversized[4..8].copy_from_slice(b"moov");
        assert_eq!(mux(&oversized, &audio, &mut out), Err(TooLarge));
        assert!(out.is_empty());
    }

    #[test]
    fn cancelling_before_and_during_copy_stops_writes_and_io_failures_propagate() {
        struct Count<'a>(&'a Cell<usize>);
        impl Write for Count<'_> {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                assert!(data.len() <= BLOCK);
                self.0.set(self.0.get() + data.len());
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut v = Cursor::new(input(true, false, BLOCK as u32));
        let mut a = Cursor::new(input(false, false, 4));
        let n = Cell::new(0);
        let mut out = Count(&n);
        assert_eq!(
            assemble(&mut v, &mut a, &mut out, &mut || Err(Error::Cancelled)),
            Err(Error::Cancelled)
        );
        assert_eq!(n.get(), 0);
        assert_eq!(
            assemble(&mut v, &mut a, &mut out, &mut || {
                if n.get() >= BLOCK {
                    Err(Error::Cancelled)
                } else {
                    Ok(())
                }
            }),
            Err(Error::Cancelled)
        );
        assert!((BLOCK..2 * BLOCK).contains(&n.get()));
        assert_eq!(
            assemble(&mut v, &mut a, &mut &mut [][..], &mut || Ok(())),
            Err(Disk)
        );

        let (video, audio) = (indexed(true), indexed(false));
        let mut full = Vec::new();
        mux(&video, &audio, &mut full).unwrap();
        let first = field(&full, b"mdat", 0) + 8;
        n.set(0);
        assert_eq!(
            assemble(
                &mut Cursor::new(video),
                &mut Cursor::new(audio),
                &mut out,
                &mut || {
                    if n.get() >= first {
                        Err(Error::Cancelled)
                    } else {
                        Ok(())
                    }
                }
            ),
            Err(Error::Cancelled)
        );
        assert_eq!(n.get(), first);
    }
}
