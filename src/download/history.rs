//! The journal contains no URLs, proxy details or image data. Video frames
//! live only on the current page and are decoded on demand off the UI thread.
use super::{
    Error, Event, basename, file,
    folder::{self, Presence},
};
use crate::storage;
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const ROWS: usize = 5;
const LIMIT: usize = 100;
static WRITER: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Saved,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub id: u64,
    pub at: i64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub result: Outcome,
    #[serde(skip)]
    pub presence: Option<Presence>,
    #[serde(skip)]
    pub preview: Option<Vec<u8>>,
}
impl Record {
    fn valid(&self) -> bool {
        if self.at <= 0
            || self.id == 0
            || (!self.name.is_empty() && file::validate(&self.name).is_err())
        {
            return false;
        }
        match (&self.path, self.result) {
            (Some(p), Outcome::Saved) => {
                !self.name.is_empty()
                    && self.bytes != 0
                    && p.is_absolute()
                    && p.as_os_str().len() <= 2048
                    && p.file_name().is_some_and(|n| n == self.name.as_str())
            }
            (None, Outcome::Failed | Outcome::Cancelled) => true,
            _ => false,
        }
    }
    pub fn available(&self) -> Option<&Path> {
        (self.presence == Some(Presence::Present))
            .then_some(self.path.as_deref())
            .flatten()
    }

    pub fn video_path(&self) -> Option<&Path> {
        let path = self.available()?;
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        (self.result == Outcome::Saved
            && crate::media::video_extension(&ext)
            && folder::can_open(path))
        .then_some(path)
    }

    /// Recheck the file immediately before the decoder opens it. Hold the
    /// local path and contents stable during extraction, including ancestors.
    pub fn video_frame(&self) -> Result<Option<Vec<u8>>, Presence> {
        let Some(path) = self.video_path() else {
            return Ok(None);
        };
        let _guards = folder::checked_file(path, self.bytes, true)?;
        Ok(crate::media::file_thumbnail(path).ok().flatten())
    }

    pub fn label(&self) -> &'static str {
        match (self.result, self.presence) {
            (Outcome::Failed, _) => crate::tr!(dl_failed),
            (Outcome::Cancelled, _) => crate::tr!(dl_stopped),
            (_, Some(Presence::Present)) => crate::tr!(dl_complete),
            (_, Some(Presence::Missing)) => crate::tr!(dl_deleted),
            (_, Some(Presence::Changed)) => crate::tr!(dl_changed),
            _ => crate::tr!(dl_unavailable),
        }
    }
}
fn read() -> Vec<Record> {
    storage::read("downloads").unwrap_or_default()
}
#[derive(Default, Debug)]
pub struct Listing {
    pub records: Vec<Record>,
    pub count: usize,
    pub page: usize,
}
impl Listing {
    pub fn pages(&self) -> usize {
        self.count.div_ceil(ROWS).max(1)
    }
    pub fn find(&self, id: u64) -> Option<&Record> {
        self.records.iter().find(|r| r.id == id)
    }
    fn from_records(
        mut entries: Vec<Record>,
        requested: usize,
        mut check: impl FnMut(&Path, u64) -> Presence,
    ) -> Self {
        entries.retain(Record::valid);
        let count = entries.len().min(LIMIT);
        let page = requested.min(count.saturating_sub(1) / ROWS);
        let records = entries
            .into_iter()
            .take(count)
            .skip(page * ROWS)
            .take(ROWS)
            .map(|mut item| {
                item.preview = None;
                item.presence = item.path.as_deref().map(|p| check(p, item.bytes));
                item
            })
            .collect();
        Self {
            records,
            count,
            page,
        }
    }
    pub fn load(page: usize) -> Self {
        Self::from_records(read(), page, folder::inspect)
    }
    pub fn clear() -> io::Result<()> {
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        storage::save("downloads", &Vec::<Record>::new())
    }
    pub fn sample(now: i64) -> Self {
        let mut records = Vec::new();
        for (i, (name, size, status)) in [
            ("Afterglow in the Alps.mp4", 128_000_000, Presence::Present),
            ("Summer Echoes.flac", 31_700_000, Presence::Present),
            ("Blue hour 03.jpg", 3_810_000, Presence::Missing),
            ("Blue hour 02.jpg", 2_320_000, Presence::Present),
            ("Blue hour 01.jpg", 2_160_000, Presence::Present),
        ]
        .into_iter()
        .enumerate()
        {
            records.push(Record {
                id: 5 - i as u64,
                at: now - ((i + 1) * 812) as i64,
                name: name.into(),
                bytes: size,
                path: Some(Path::new(r"C:\Downloads").join(name)),
                result: Outcome::Saved,
                presence: Some(status),
                preview: None,
            });
        }
        Self {
            count: records.len(),
            records,
            page: 0,
        }
    }
}

/// A record per published file, never one per progress event. One atomic
/// write per transfer keeps large albums off the UI thread.
#[derive(Default)]
pub struct Journal {
    entries: Vec<Record>,
    item: Option<String>,
}
impl Journal {
    pub fn observe(&mut self, event: &Event, now: i64) {
        let (result, path, bytes, name) = match event {
            Event::Item { name, .. } => {
                self.item = Some(name.clone());
                return;
            }
            Event::Saved(path, size) => {
                self.item = None;
                (Outcome::Saved, Some(path.to_owned()), *size, basename(path))
            }
            Event::Finished(Err(error)) => {
                let name = self.item.take().unwrap_or_default();
                let result = if *error == Error::Cancelled {
                    Outcome::Cancelled
                } else {
                    Outcome::Failed
                };
                (result, None, 0, name)
            }
            _ => return,
        };
        self.entries.push(Record {
            id: 0,
            at: now,
            name,
            path,
            bytes,
            result,
            presence: None,
            preview: None,
        });
    }
    fn merge(self, entries: &mut Vec<Record>) {
        entries.retain(Record::valid);
        let mut id = entries.iter().map(|r| r.id).max().unwrap_or_default();
        for mut item in self.entries {
            id = id.wrapping_add(1).max(1);
            item.id = id;
            if !item.valid() {
                continue;
            }
            // A re-used path now belongs to the new file.
            entries.retain(|r| r.id != item.id && (item.path.is_none() || item.path != r.path));
            entries.insert(0, item);
        }
        entries.truncate(LIMIT);
    }
    pub fn commit(self) -> io::Result<()> {
        if self.entries.is_empty() {
            return Ok(());
        }
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let mut records = read();
        self.merge(&mut records);
        while serde_json::to_vec(&records)?.len() > storage::LIMIT as usize {
            records.truncate(records.len() * 9 / 10);
        }
        storage::save("downloads", &records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn previews_are_transient_and_only_for_existing_local_videos() {
        let mut item = Listing::sample(1_798_538_400).records.remove(0);
        assert!(item.video_path().is_some());
        let before = serde_json::to_string(&item).unwrap();
        item.preview = Some(vec![27; 80 * 80 * 4]);
        assert_eq!(serde_json::to_string(&item).unwrap(), before);
        let restored: Record = serde_json::from_str(&before).unwrap();
        assert!(restored.preview.is_none() && restored.available().is_none());
        for state in [Presence::Changed, Presence::Missing, Presence::Unavailable] {
            item.presence = Some(state);
            assert!(item.video_frame().unwrap().is_none());
        }
        item.presence = Some(Presence::Present);
        for path in [
            r"C:\Downloads\song.mp3",
            r"C:\Downloads\cover.jpg",
            r"C:\Downloads\clip.mp4.exe",
            r"\\remote\files\clip.mp4",
            r"C:\Downloads\file.mp4:part.mp4",
        ] {
            item.path = Some(path.into());
            assert!(item.video_path().is_none());
        }
        item.path = Some(r"C:\Downloads\CLIP.MP4".into());
        assert!(item.video_path().is_some());
    }

    #[test]
    fn a_video_removed_or_replaced_after_the_initial_listing_is_not_decoded() {
        let path = std::env::temp_dir().join(format!("barlets-frame-{}.mp4", std::process::id()));
        let f = std::fs::File::create_new(&path).unwrap();
        f.set_len(11).unwrap();
        drop(f);
        let mut item = Listing::sample(1_798_538_400).records.remove(0);
        item.path = Some(path.clone());
        item.name = basename(&path);
        item.bytes = 10;
        let result = item.video_frame();
        std::fs::remove_file(path).unwrap();
        assert_eq!(result, Err(Presence::Changed));
        assert_eq!(item.video_frame(), Err(Presence::Missing));
    }

    #[test]
    fn history_tracks_files_not_urls_or_previews() {
        let mut batch = Journal::default();
        for (i, length) in [(1, 17), (2, 29)] {
            let path = Path::new(r"C:\Downloads").join(format!("photo-{i}.jpg"));
            batch.observe(
                &Event::Item {
                    name: basename(&path),
                    size: Some(length),
                    index: i,
                    count: 3,
                },
                500,
            );
            batch.observe(&Event::Saved(path, length), 501);
        }
        batch.observe(
            &Event::Item {
                name: "third.jpg".into(),
                size: None,
                index: 3,
                count: 3,
            },
            502,
        );
        batch.observe(&Event::Finished(Err(Error::Cancelled)), 504);
        let mut all = Vec::new();
        batch.merge(&mut all);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].result, Outcome::Cancelled);
        assert!(all[0].path.is_none());
        assert_eq!(all[1].bytes, 29);
        assert_eq!(all[2].bytes, 17);
        let stored = serde_json::to_string(&all).unwrap();
        assert!(!stored.contains("http") && !stored.contains("cover") && !stored.contains("proxy"));
        assert!(!stored.contains("presence"));
        let list: Vec<Record> = serde_json::from_str(&stored).unwrap();
        assert_eq!(list[2].path, all[2].path);
    }
    #[test]
    fn cap_pages_and_recheck_only_the_visible_rows() {
        let mut all = Vec::new();
        for i in 0..125 {
            let mut j = Journal::default();
            let path = PathBuf::from(format!("C:\\Music\\day {i}.mp3"));
            j.observe(&Event::Saved(path, 200), 120 + i);
            j.merge(&mut all);
        }
        assert_eq!(all.len(), LIMIT);
        assert_eq!(all[0].name, "day 124.mp3");
        let mut calls = 0;
        let batch = Listing::from_records(all, usize::MAX, |_, _| {
            calls += 1;
            Presence::Missing
        });
        assert_eq!(batch.page + 1, batch.pages());
        assert_eq!(calls, ROWS);
        assert_eq!(batch.records[0].presence, Some(Presence::Missing));
        assert!(batch.records[0].available().is_none());
    }
    #[test]
    fn invalid_or_mismatched_history_never_makes_paths_actionable() {
        let mut journal = Journal::default();
        journal.observe(&Event::Saved(PathBuf::from(r"C:\test\clip.mp4"), 40), 100);
        journal.observe(&Event::Finished(Err(Error::Network)), 101);
        let mut all = Vec::new();
        journal.merge(&mut all);
        let old = all[1].id;
        assert_ne!(all[0].id, old);
        assert!(all[0].path.is_none());
        all[1].path = Some(PathBuf::from(r"C:\test\program.exe"));
        let list = Listing::from_records(all, 0, |_, _| panic!("path was inspected"));
        assert!(list.records.iter().all(|r| r.id != old));
        assert!(list.records[0].available().is_none());
    }
}
